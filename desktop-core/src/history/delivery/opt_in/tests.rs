//! The opt-in floor at the delivery boundary: what a job may prepare, claim
//! and dispatch, with no exclusion row written for the session.
use super::*;

fn identity(key: &str) -> SessionIdentity {
    let (source, session_id) = key.split_once(':').unwrap();
    SessionIdentity {
        source: source.into(),
        session_id: session_id.into(),
    }
}

fn store() -> (tempfile::TempDir, Connection) {
    let directory = tempfile::tempdir().unwrap();
    let conn = open_db(&directory.path().join("history.db")).unwrap();
    (directory, conn)
}

/// Captures `key` with one synthetic prompt, as the capture does before
/// this desktop can write anything for it.
fn capture(conn: &Connection, key: &str) {
    let id = identity(key);
    let evidence = test_evidence(conn);
    evidence
        .execute(
            "INSERT OR IGNORE INTO sessions(source,session_id) VALUES (?,?)",
            params![id.source, id.session_id],
        )
        .unwrap();
    evidence
        .execute(
            "INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES (?,?,?,1,'user','text','synthetic text')",
            params![id.source, id.session_id, format!("{key}-event")],
        )
        .unwrap();
}

fn config(instance: &str) -> DeliveryJobConfig {
    DeliveryJobConfig {
        destination_id: "fixture".into(),
        instance_id: instance.into(),
        account_id: "fixture-account".into(),
        mapping_version: "1".into(),
        selection: ExportSelection {
            all_sources: true,
            kinds: SUPPORTED_KINDS.iter().map(|kind| (*kind).into()).collect(),
            ..ExportSelection::default()
        },
        limits: DeliveryLimits::default(),
    }
}

fn all_job(conn: &Connection, instance: &str) -> String {
    create_job(conn, &config(instance), 1).unwrap().job_id
}

/// Every session (`source:id`) a job prepares, claims, stores a dispatch
/// body for, validates for dispatch and has acknowledged, until it has
/// nothing left.
fn sent(conn: &Connection, job: &str) -> HashSet<String> {
    let mut sessions = HashSet::new();
    for _ in 0..100 {
        let now = worker::system_clock();
        let prepared = prepare_batch(conn, job, now).unwrap();
        if prepared.batch_id.is_none() {
            if prepared.bootstrap_complete && prepared.scanned_records == 0 {
                return sessions;
            }
            continue;
        }
        let Some(claim) = claim_batch(conn, job, "opt-in-test", 30_000, &|| now).unwrap() else {
            continue;
        };
        sessions.extend(
            claim
                .batch
                .records
                .iter()
                .filter_map(|r| Some(format!("{}:{}", r.source, r.session_id.as_deref()?))),
        );
        store_prepared_payload(
            conn,
            &claim.lease,
            &claim.batch.mapping_version,
            "application/json",
            "{}",
            &|| now,
        )
        .unwrap();
        validate_dispatch(conn, &claim.lease, &|| now).unwrap();
        acknowledge(
            conn,
            &claim.lease,
            &DeliveryAcknowledgment {
                batch_id: claim.batch.batch_id.clone(),
                accepted_revision_ids: claim
                    .batch
                    .records
                    .iter()
                    .map(|r| r.revision_id.clone())
                    .collect(),
                unsupported_revision_ids: vec![],
                suppressed_revision_ids: vec![],
                rejected_revision_ids: vec![],
                isolation_frontier: vec![],
                acceptance_level: AcceptanceLevel::Durable,
            },
            &|| now,
        )
        .unwrap();
    }
    panic!("bounded opt-in fixture did not drain");
}

#[test]
fn only_grok_bot_needs_an_opt_in() {
    assert_eq!(OPT_IN_SOURCES, ["grok-bot"]);
    assert!(requires_opt_in("grok-bot"));
    for source in ["codex", "claude", "grok", "cursor", "openclaw"] {
        assert!(!requires_opt_in(source), "{source}");
    }
}

#[test]
fn an_all_sources_job_never_sends_a_grok_bot_session_captured_after_it_started() {
    let (_directory, conn) = store();
    capture(&conn, "codex:before");
    capture(&conn, "grok-bot:before");
    let job = all_job(&conn, "race");
    // Captured after the job exists, with no exclusion row: the race window.
    capture(&conn, "grok-bot:after");
    capture(&conn, "codex:after");
    assert_eq!(
        sent(&conn, &job),
        HashSet::from(["codex:before".to_string(), "codex:after".to_string()])
    );
    for key in ["grok-bot:before", "grok-bot:after"] {
        let id = identity(key);
        assert!(!is_explicitly_excluded(&conn, &id).unwrap(), "{key}");
        assert!(!is_shareable(&conn, &id).unwrap(), "{key}");
        assert!(is_shareable_in(&conn, &id, true).unwrap(), "{key}");
        assert!(awaits_opt_in(&conn, &id).unwrap(), "{key}");
        assert!(needs_opt_in(&conn, &id, false).unwrap(), "{key}");
        assert!(!needs_opt_in(&conn, &id, true).unwrap(), "{key}");
    }
    assert!(is_shareable(&conn, &identity("codex:after")).unwrap());
}

#[test]
fn opting_in_needs_a_new_generation_and_then_sends_the_whole_session() {
    let (_directory, conn) = store();
    capture(&conn, "grok-bot:bot");
    let job = all_job(&conn, "first");
    assert!(sent(&conn, &job).is_empty());
    let bot = identity("grok-bot:bot");
    let error = set_opted_in(&conn, &bot, true).unwrap_err();
    assert!(
        error.to_string().contains("DELIVERY_GENERATION_REQUIRED"),
        "{error:#}"
    );
    assert!(!is_opted_in(&conn, &bot).unwrap());
    cancel_job(&conn, &job).unwrap();
    set_opted_in(&conn, &bot, true).unwrap();
    // Idempotent, and ignored for a source without the floor.
    set_opted_in(&conn, &bot, true).unwrap();
    set_opted_in(&conn, &identity("codex:x"), true).unwrap();
    assert!(!is_opted_in(&conn, &identity("codex:x")).unwrap());
    let job = all_job(&conn, "second");
    assert_eq!(
        sent(&conn, &job),
        HashSet::from(["grok-bot:bot".to_string()])
    );
    assert!(is_shareable(&conn, &bot).unwrap());
    assert!(!needs_opt_in(&conn, &bot, false).unwrap());
}

#[test]
fn opting_out_withholds_a_batch_already_claimed_before_it_is_dispatched() {
    let (_directory, conn) = store();
    capture(&conn, "grok-bot:bot");
    let bot = identity("grok-bot:bot");
    set_opted_in(&conn, &bot, true).unwrap();
    let job = all_job(&conn, "claimed");
    let now = worker::system_clock();
    prepare_batch(&conn, &job, now).unwrap();
    let claim = claim_batch(&conn, &job, "old-worker", 30_000, &|| now)
        .unwrap()
        .unwrap();
    assert!(claim
        .batch
        .records
        .iter()
        .any(|r| r.session_id.as_deref() == Some("bot")));
    set_opted_in(&conn, &bot, false).unwrap();
    assert!(!is_opted_in(&conn, &bot).unwrap());
    assert!(store_prepared_payload(
        &conn,
        &claim.lease,
        &claim.batch.mapping_version,
        "application/json",
        "{}",
        &|| now
    )
    .is_err());
    assert!(sent(&conn, &job).is_empty());
}

#[test]
fn a_selected_sessions_job_sends_a_chosen_grok_bot_session_without_an_opt_in() {
    let (_directory, conn) = store();
    capture(&conn, "grok-bot:chosen");
    capture(&conn, "grok-bot:other");
    let job = create_session_job(&conn, &config("selected"), 1)
        .unwrap()
        .job_id;
    set_job_session(&conn, &job, &identity("grok-bot:chosen"), true).unwrap();
    assert_eq!(
        sent(&conn, &job),
        HashSet::from(["grok-bot:chosen".to_string()])
    );
    assert!(!is_opted_in(&conn, &identity("grok-bot:chosen")).unwrap());
}

#[test]
fn the_census_counts_a_grok_bot_session_as_shared_only_once_opted_in() {
    let (_directory, conn) = store();
    capture(&conn, "codex:a");
    capture(&conn, "grok-bot:bot");
    let job = all_job(&conn, "census");
    refresh_session_census(&conn).unwrap();
    let counts = session_counts(&conn, &job).unwrap().unwrap();
    assert_eq!((counts.total, counts.shared, counts.excluded), (2, 1, 1));
    // An automatic exclusion row is counted once, not twice.
    set_policy_excluded(&conn, &identity("grok-bot:bot"), true).unwrap();
    let counts = session_counts(&conn, &job).unwrap().unwrap();
    assert_eq!((counts.total, counts.shared, counts.excluded), (2, 1, 1));
    cancel_job(&conn, &job).unwrap();
    set_policy_excluded(&conn, &identity("grok-bot:bot"), false).unwrap();
    set_opted_in(&conn, &identity("grok-bot:bot"), true).unwrap();
    let job = all_job(&conn, "census-again");
    let counts = session_counts(&conn, &job).unwrap().unwrap();
    assert_eq!((counts.total, counts.shared, counts.excluded), (2, 2, 0));
}

#[test]
fn a_store_without_the_opt_in_table_fails_closed() {
    let (_directory, conn) = store();
    capture(&conn, "grok-bot:bot");
    let bot = identity("grok-bot:bot");
    conn.execute_batch("DROP TABLE delivery_upload_opt_ins;")
        .unwrap();
    assert!(!is_opted_in(&conn, &bot).unwrap());
    assert!(awaits_opt_in(&conn, &bot).unwrap());
    assert!(!is_shareable(&conn, &bot).unwrap());
    let job = all_job(&conn, "old-store");
    refresh_session_census(&conn).unwrap();
    assert_eq!(session_counts(&conn, &job).unwrap().unwrap().shared, 0);
    assert!(sent(&conn, &job).is_empty());
}

#[test]
fn the_opt_in_floor_lists_only_the_sources_sessions() {
    let (_directory, conn) = store();
    for key in ["codex:a", "grok-bot:one", "grok-bot:two", "grok:three"] {
        capture(&conn, key);
    }
    assert_eq!(
        opt_in_session_identities(&conn).unwrap(),
        vec![identity("grok-bot:one"), identity("grok-bot:two")]
    );
    let job = all_job(&conn, "listing");
    cancel_job(&conn, &job).unwrap();
    set_opted_in(&conn, &identity("grok-bot:two"), true).unwrap();
    assert_eq!(
        awaiting_opt_in(&conn).unwrap(),
        vec![identity("grok-bot:one")]
    );
}

#[test]
fn a_weekly_grok_bot_session_shares_its_bots_opt_in() {
    let (_directory, conn) = store();
    for key in [
        "grok-bot:bot@2026-W52",
        "grok-bot:bot@2027-W01",
        "grok-bot:other@2026-W52",
    ] {
        capture(&conn, key);
    }
    assert_eq!(opt_in_key("bot@2026-W52"), "bot");
    assert_eq!(opt_in_key("bot"), "bot");
    assert_eq!(opt_in_key("bot@x"), "bot@x");
    assert_eq!(opt_in_key("a@b@2026-W01"), "a@b");
    let job = all_job(&conn, "weekly");
    cancel_job(&conn, &job).unwrap();
    // Turning one week on turns its bot on: the next week needs no new choice.
    set_opted_in(&conn, &identity("grok-bot:bot@2026-W52"), true).unwrap();
    assert!(is_opted_in(&conn, &identity("grok-bot:bot@2027-W01")).unwrap());
    assert!(is_opted_in(&conn, &identity("grok-bot:bot")).unwrap());
    assert!(!is_opted_in(&conn, &identity("grok-bot:other@2026-W52")).unwrap());
    assert_eq!(
        awaiting_opt_in(&conn).unwrap(),
        vec![identity("grok-bot:other@2026-W52")]
    );
    // Turning any week off turns the bot off.
    set_opted_in(&conn, &identity("grok-bot:bot@2027-W01"), false).unwrap();
    assert!(!is_opted_in(&conn, &identity("grok-bot:bot@2026-W52")).unwrap());
}
