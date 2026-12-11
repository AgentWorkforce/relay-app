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

/// The mark is recorded once, keeps its first time, and lifts with the
/// session's exclusion: turning upload on again clears it.
#[test]
fn the_mark_is_kept_once_and_lifts_with_the_exclusion() {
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
    assert!(erased_sessions(&conn).unwrap().is_empty());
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
