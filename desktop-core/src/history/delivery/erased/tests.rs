use super::*;

const ERASED: &str = "erased";
const LIVE: &str = "live";

fn id(session_id: &str) -> SessionIdentity {
    SessionIdentity {
        source: "claude".into(),
        session_id: session_id.into(),
    }
}

/// Three events of the session Agent Relay erases, then one of a live
/// session, two records a batch: the second batch carries both sessions.
fn job() -> (tempfile::TempDir, Connection, String) {
    let directory = tempfile::tempdir().unwrap();
    let conn = open_db(&directory.path().join("history.db")).unwrap();
    for (n, session) in [ERASED, ERASED, ERASED, LIVE].iter().enumerate() {
        test_evidence(&conn)
            .execute(
                "INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude',?1,?2,42,'user','text','erased')",
                params![session, format!("event-{n}")],
            )
            .unwrap();
    }
    let config = DeliveryJobConfig {
        destination_id: "fixture".into(),
        instance_id: "erased".into(),
        account_id: "fixture-account".into(),
        mapping_version: "1".into(),
        selection: ExportSelection {
            all_sources: true,
            kinds: vec!["session_event".into()],
            ..ExportSelection::default()
        },
        limits: DeliveryLimits {
            max_batch_records: 2,
            ..DeliveryLimits::default()
        },
    };
    let job = create_job(&conn, &config, 0).unwrap().job_id;
    (directory, conn, job)
}

fn acknowledged(claim: &ClaimedBatch, erased: Vec<SessionIdentity>) -> DeliveryAcknowledgment {
    DeliveryAcknowledgment {
        batch_id: claim.batch.batch_id.clone(),
        accepted_revision_ids: claim
            .batch
            .records
            .iter()
            .map(|record| record.revision_id.clone())
            .collect(),
        unsupported_revision_ids: vec![],
        suppressed_revision_ids: vec![],
        rejected_revision_ids: vec![],
        isolation_frontier: vec![],
        acceptance_level: AcceptanceLevel::Durable,
        erased_sessions: erased,
    }
}

fn claim(conn: &Connection, job_id: &str, clock: &dyn Fn() -> i64) -> Option<ClaimedBatch> {
    let claim = claim_batch(conn, job_id, "worker", 30_000, clock).unwrap()?;
    store_prepared_payload(conn, &claim.lease, "1", "application/json", "{}", clock).unwrap();
    Some(claim)
}

fn sessions_of(claim: &ClaimedBatch) -> Vec<String> {
    claim
        .batch
        .records
        .iter()
        .filter_map(|record| record.session_id.clone())
        .collect()
}

fn explicit_deny(conn: &Connection, identity: &SessionIdentity) -> Option<bool> {
    conn.query_row(
        "SELECT explicit_deny FROM delivery_exclusions WHERE source=? AND session_id=?",
        params![identity.source, identity.session_id],
        |row| row.get(0),
    )
    .optional()
    .unwrap()
}

/// The bug this closes: after a person deleted a session in Agent Relay, the
/// receiver acknowledged its next batches (200) and dropped them, and the
/// Desktop went on sending that session. Now the receipt's erased session
/// is turned off as the batch settles, and no later claim sends its records.
#[test]
fn an_erased_session_settles_off_and_no_later_claim_sends_it() {
    let (_directory, conn, job_id) = job();
    let clock = || 1_000;
    prepare_batch(&conn, &job_id, 0).unwrap();
    let first = claim(&conn, &job_id, &clock).unwrap();
    assert_eq!(sessions_of(&first), [ERASED, ERASED]);
    let settled = settle(
        &conn,
        &first.lease,
        &acknowledged(&first, vec![id(ERASED)]),
        &clock,
    )
    .unwrap();
    assert!(settled.complete);

    assert_eq!(erased_sessions(&conn).unwrap(), HashSet::from([id(ERASED)]));
    assert!(is_explicitly_excluded(&conn, &id(ERASED)).unwrap());
    assert_eq!(
        explicit_deny(&conn, &id(ERASED)),
        Some(true),
        "Upload off, as a person's own deny"
    );
    assert!(!is_shareable(&conn, &id(ERASED)).unwrap());
    assert!(user_exclusions(&conn).unwrap().contains(&id(ERASED)));
    assert!(is_shareable(&conn, &id(LIVE)).unwrap());

    // Everything else of the job still uploads; nothing of the erased
    // session is ever claimed again.
    let mut sent = vec![];
    loop {
        prepare_batch(&conn, &job_id, 0).unwrap();
        let Some(next) = claim(&conn, &job_id, &clock) else {
            break;
        };
        sent.extend(sessions_of(&next));
        assert!(
            settle(&conn, &next.lease, &acknowledged(&next, vec![]), &clock)
                .unwrap()
                .complete
        );
    }
    assert!(!sent.iter().any(|session| session == ERASED), "{sent:?}");
    assert!(sent.iter().any(|session| session == LIVE), "{sent:?}");
}

/// A receipt can only turn off a session its batch carried; a malformed or
/// foreign entry changes nothing.
#[test]
fn a_receipt_cannot_turn_off_a_session_its_batch_did_not_carry() {
    let (_directory, conn, job_id) = job();
    let clock = || 1_000;
    prepare_batch(&conn, &job_id, 0).unwrap();
    let first = claim(&conn, &job_id, &clock).unwrap();
    let foreign = vec![
        id(LIVE),
        id("elsewhere"),
        SessionIdentity {
            source: "codex".into(),
            session_id: ERASED.into(),
        },
    ];
    assert!(
        settle(&conn, &first.lease, &acknowledged(&first, foreign), &clock)
            .unwrap()
            .complete
    );
    assert!(erased_sessions(&conn).unwrap().is_empty());
    assert!(!is_explicitly_excluded(&conn, &id(LIVE)).unwrap());
    assert!(!is_explicitly_excluded(&conn, &id("elsewhere")).unwrap());
}

/// The mark is recorded once and keeps its first time. Removing the
/// exclusion by any other path leaves it (review blocker); only the person
/// turning the session's upload on again lifts it, with the deny.
#[test]
fn the_mark_is_kept_once_and_only_the_persons_decision_lifts_it() {
    let (_directory, conn, job_id) = job();
    prepare_batch(&conn, &job_id, 0).unwrap();
    let first = claim(&conn, &job_id, &|| 1_000).unwrap();
    let twice = vec![id(ERASED), id(ERASED)];
    settle(&conn, &first.lease, &acknowledged(&first, twice), &|| 1_000).unwrap();
    let erased_ms: i64 = conn
        .query_row(
            "SELECT erased_ms FROM delivery_erased_sessions",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(erased_ms, 1_000);
    conn.execute(
        "DELETE FROM delivery_exclusions WHERE source='claude' AND session_id=?",
        [ERASED],
    )
    .unwrap();
    assert!(is_erased(&conn, &id(ERASED)).unwrap(), "no trigger lifts it");
    set_session_excluded(&conn, &id(ERASED), true).unwrap();
    // Re-inclusion needs the affected job cancelled first, as in the app: the
    // guard refuses it otherwise, and the refusal keeps the mark.
    let refused = set_session_excluded(&conn, &id(ERASED), false).unwrap_err();
    assert!(refused.to_string().contains("DELIVERY_GENERATION_REQUIRED"));
    assert!(is_erased(&conn, &id(ERASED)).unwrap());
    cancel_job(&conn, &job_id).unwrap();
    set_session_excluded(&conn, &id(ERASED), false).unwrap();
    assert!(erased_sessions(&conn).unwrap().is_empty());
    assert!(!is_explicitly_excluded(&conn, &id(ERASED)).unwrap());
}

/// Review blocker: a fresh selection brings a parent's subagents in through
/// delegation, which lifts a subagent's exclusion. An erased subagent stays
/// off and marked; a subagent that is not erased still comes in with it.
#[test]
fn a_parents_selection_never_lifts_its_erased_subagent() {
    let directory = tempfile::tempdir().unwrap();
    let conn = open_db(&directory.path().join("history.db")).unwrap();
    test_evidence(&conn)
        .execute_batch(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES
               ('claude','parent','Work',10),('claude','gone-child','Delegated',20),('claude','kept-child','Delegated',30);
             INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES
               ('claude','parent','edge-1','gone-child','delegated','observed','test',1,1),
               ('claude','parent','edge-2','kept-child','delegated','observed','test',1,1);",
        )
        .unwrap();
    // Both subagents were withheld; Agent Relay erased one of them.
    set_session_excluded(&conn, &id("kept-child"), true).unwrap();
    set_session_excluded(&conn, &id("gone-child"), true).unwrap();
    conn.execute("INSERT INTO delivery_erased_sessions(source,session_id,erased_ms) VALUES('claude','gone-child',1)", []).unwrap();
    let config = DeliveryJobConfig {
        destination_id: "fixture".into(),
        instance_id: "delegation".into(),
        account_id: "fixture-account".into(),
        mapping_version: "1".into(),
        selection: ExportSelection {
            all_sources: true,
            kinds: vec!["session_event".into()],
            ..ExportSelection::default()
        },
        limits: DeliveryLimits::default(),
    };
    let job_id = create_session_job(&conn, &config, 0).unwrap().job_id;
    set_job_session(&conn, &job_id, &id("parent"), true).unwrap();
    let members = job_sessions(&conn, &job_id).unwrap();
    assert!(members.contains(&id("kept-child")), "delegation still works");
    assert!(!is_explicitly_excluded(&conn, &id("kept-child")).unwrap());
    assert!(!members.contains(&id("gone-child")));
    assert!(is_explicitly_excluded(&conn, &id("gone-child")).unwrap());
    assert!(is_erased(&conn, &id("gone-child")).unwrap());
}

/// Review finding (concurrent drains): one receipt's erasure fences every
/// active job, so a sibling already sent cannot settle. Its receipt's own
/// erasure is still recorded, so the retry never sends that session again.
#[test]
fn a_fenced_batch_still_records_its_receipts_erasure() {
    let (_directory, conn, job_id) = job();
    let clock = || 1_000;
    prepare_batch(&conn, &job_id, 0).unwrap();
    let first = claim(&conn, &job_id, &clock).unwrap();
    // Any exclusion (here another session's) fences the lease.
    set_session_excluded(&conn, &id("elsewhere"), true).unwrap();
    let fenced = settle(&conn, &first.lease, &acknowledged(&first, vec![id(ERASED)]), &clock);
    assert!(fenced.unwrap_err().is::<retry::LeaseFenced>());
    assert!(is_erased(&conn, &id(ERASED)).unwrap());
    assert_eq!(explicit_deny(&conn, &id(ERASED)), Some(true));
    assert!(!is_erased(&conn, &id(LIVE)).unwrap());
}

/// A store this build never opened (no table) reads as none, so a
/// read-only listing over an older collector's store does not fail.
#[test]
fn a_store_without_the_table_has_none() {
    let conn = Connection::open_in_memory().unwrap();
    assert!(erased_sessions(&conn).unwrap().is_empty());
}

/// Older journals and receivers: an acknowledgment without the field reads
/// as none, and one with none writes no field.
#[test]
fn the_acknowledgment_field_is_optional_on_the_wire() {
    let old = r#"{"batch_id":"b","accepted_revision_ids":[],"unsupported_revision_ids":[],"acceptance_level":"durable"}"#;
    let ack: DeliveryAcknowledgment = serde_json::from_str(old).unwrap();
    assert!(ack.erased_sessions.is_empty());
    assert!(!serde_json::to_string(&ack)
        .unwrap()
        .contains("erased_sessions"));
}
