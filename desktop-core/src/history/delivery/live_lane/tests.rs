use super::*;
pub(super) fn fixture() -> (tempfile::TempDir, Connection, String, String) {
    let (dir, conn, parent) = parent_fixture();
    let child = ensure(&conn, &parent, 0).unwrap().unwrap();
    (dir, conn, parent, child)
}

fn parent_fixture() -> (tempfile::TempDir, Connection, String) {
    let dir = tempfile::tempdir().unwrap();
    let conn = open_db(&dir.path().join("history.db")).unwrap();
    for n in 0..20 {
        event(&conn, &format!("old-{n}"), "old");
    }
    let parent = create_job(
        &conn,
        &DeliveryJobConfig {
            destination_id: "fixture".into(),
            instance_id: "fixture".into(),
            account_id: "fixture-account".into(),
            mapping_version: "1".into(),
            selection: ExportSelection {
                all_sources: true,
                kinds: vec!["session_event".into()],
                ..Default::default()
            },
            limits: DeliveryLimits {
                max_batch_records: 1,
                ..Default::default()
            },
        },
        0,
    )
    .unwrap()
    .job_id;
    (dir, conn, parent)
}
pub(super) fn event(conn: &Connection, id: &str, session: &str) {
    test_evidence(conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude',?1,?2,42,'user','text','synthetic')",params![session,id]).unwrap();
}
pub(super) fn hot(conn: &Connection) {
    let path = std::path::Path::new(conn.path().unwrap()).with_file_name("history.db");
    let ids = capturing(&path, feed::head(conn).unwrap(), "fixture", "fixture").unwrap();
    event(conn, "fresh-event", "fresh");
    captured(&path, &ids, feed::head(conn).unwrap()).unwrap();
}
pub(super) fn claim(conn: &Connection, id: &str) -> ClaimedBatch {
    prepare_batch(conn, id, 0).unwrap();
    claim_batch(conn, id, "fixture-worker", 30_000, &|| 100)
        .unwrap()
        .unwrap()
}
fn ack(conn: &Connection, c: &ClaimedBatch) {
    store_prepared_payload(conn, &c.lease, "1", "application/json", "{}", &|| 100).unwrap();
    acknowledge(
        conn,
        &c.lease,
        &DeliveryAcknowledgment {
            batch_id: c.batch.batch_id.clone(),
            accepted_revision_ids: c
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
            erased_sessions: vec![],
        },
        &|| 100,
    )
    .unwrap();
}
#[test]
fn a_hot_receipt_never_advances_the_historical_cursor_or_retention_floor() {
    let (_dir, conn, parent, child) = fixture();
    let old = claim(&conn, &parent);
    hot(&conn);
    let before = status(&conn, &parent).unwrap();
    let fresh = claim(&conn, &child);
    assert_eq!(fresh.batch.records[0].session_id.as_deref(), Some("fresh"));
    assert_eq!(fresh.batch.origin_id, old.batch.origin_id);
    ack(&conn, &fresh);
    let after = status(&conn, &parent).unwrap();
    assert_eq!(after.journal_cursor, before.journal_cursor);
    assert_eq!(after.acknowledged_cursor, 0);
    assert_eq!(
        crate::history::retention::upload_floor(&conn).unwrap(),
        Some(0)
    );
    assert_eq!(after.live_lane.unwrap().acknowledged_records, 1);
    assert_eq!(
        status(&conn, &child).unwrap().acknowledged_cursor,
        0,
        "a sparse receipt must never claim contiguous feed coverage, including for an older helper"
    );
    ack(&conn, &old);
    assert!(status(&conn, &parent).unwrap().acknowledged_cursor > 0);
    assert_eq!(list_jobs(&conn).unwrap().len(), 1);
}

#[test]
fn full_parent_coverage_retires_an_unprepared_urgency_span_without_a_fake_child_receipt() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    loop {
        if prepare_batch(&conn, &parent, 0).unwrap().batch_id.is_none() {
            break;
        }
        let c = claim_batch(&conn, &parent, "history", 30_000, &|| 100)
            .unwrap()
            .unwrap();
        ack(&conn, &c);
    }
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_records, 21);
    assert!(prepare_batch(&conn, &child, 0).unwrap().batch_id.is_none());
    let child_status = status(&conn, &child).unwrap();
    assert_eq!(child_status.acknowledged_records, 0);
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 0);
}

#[test]
fn a_busy_urgency_queue_does_not_hold_local_capture_or_lose_historical_coverage() {
    let (dir, conn, parent, _child) = fixture();
    let before = feed::head(&conn).unwrap();
    let locked = write_transaction(&conn).unwrap();
    event(&conn, "captured-while-queue-busy", "fresh");
    let started = std::time::Instant::now();
    assert!(capturing(&dir.path().join("history.db"), before, "fixture", "fixture").is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    drop(locked);
    loop {
        if prepare_batch(&conn, &parent, 0).unwrap().batch_id.is_none() {
            break;
        }
        let c = claim_batch(&conn, &parent, "history", 30_000, &|| 100)
            .unwrap()
            .unwrap();
        ack(&conn, &c);
    }
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_records, 21);
}

#[test]
fn explicit_parent_retry_recovers_an_independent_child_block() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    let c = claim(&conn, &child);
    record_failure(
        &conn,
        &c.lease,
        DeliveryFailure::PermissionDenied,
        None,
        &|| 100,
    )
    .unwrap();
    assert_eq!(job_state(&conn, &parent).unwrap(), "active");
    assert_eq!(job_state(&conn, &child).unwrap(), "blocked");
    retry_job(&conn, &parent).unwrap();
    assert_eq!(job_state(&conn, &child).unwrap(), "active");
    assert_eq!(status(&conn, &child).unwrap().failure, None);
}
#[test]
fn restart_mid_batch_preserves_exact_bytes_and_parent_gap() {
    let (dir, conn, parent, child) = fixture();
    hot(&conn);
    let c = claim(&conn, &child);
    store_prepared_payload(
        &conn,
        &c.lease,
        "1",
        "application/json",
        "{\"synthetic\":true}",
        &|| 100,
    )
    .unwrap();
    let bytes = validate_dispatch(&conn, &c.lease, &|| 100).unwrap();
    drop(conn);
    let conn = open_db(&dir.path().join("history.db")).unwrap();
    let retried = claim_batch(&conn, &child, "replacement", 30_000, &|| 40_000)
        .unwrap()
        .unwrap();
    assert_eq!(retried.batch, c.batch);
    assert_eq!(retried.prepared.as_ref(), Some(&bytes));
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_cursor, 0);
}
#[test]
fn a_live_tombstone_has_the_same_record_identity_and_a_higher_revision_than_held_history() {
    let (_dir, conn, parent, child) = fixture();
    let old = claim(&conn, &parent);
    let uid = old.batch.records[0].payload["event_uid"].as_str().unwrap();
    let before = feed::head(&conn).unwrap();
    test_evidence(&conn)
        .execute("DELETE FROM session_events WHERE event_uid=?", [uid])
        .unwrap();
    offer(&conn, before, feed::head(&conn).unwrap()).unwrap();
    let delete = claim(&conn, &child);
    assert_eq!(delete.batch.origin_id, old.batch.origin_id);
    assert_eq!(
        delete.batch.records[0].record_id,
        old.batch.records[0].record_id
    );
    assert!(delete.batch.records[0].revision > old.batch.records[0].revision);
    assert_eq!(delete.batch.records[0].operation, "delete");
    // The receiver's existing per-origin revision fence must reject the
    // old immutable upsert after this tombstone; changing origin breaks it.
}
#[test]
fn parent_controls_fence_a_live_dispatch_and_resume_preserves_child_failure() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    let c = claim(&conn, &child);
    store_prepared_payload(&conn, &c.lease, "1", "application/json", "{}", &|| 100).unwrap();
    pause_job(&conn, &parent).unwrap();
    assert!(validate_dispatch(&conn, &c.lease, &|| 100).is_err());
    assert_eq!(job_state(&conn, &child).unwrap(), "paused");
    assert!(resume_job(&conn, &child).is_err());
    resume_job(&conn, &parent).unwrap();
    assert_eq!(job_state(&conn, &child).unwrap(), "active");
    let replacement = claim_batch(&conn, &child, "replacement", 30_000, &|| 40_000)
        .unwrap()
        .unwrap();
    record_failure(
        &conn,
        &replacement.lease,
        DeliveryFailure::PermissionDenied,
        None,
        &|| 40_000,
    )
    .unwrap();
    pause_job(&conn, &parent).unwrap();
    assert_eq!(job_state(&conn, &child).unwrap(), "paused");
    resume_job(&conn, &parent).unwrap();
    assert_eq!(job_state(&conn, &child).unwrap(), "blocked");
    assert_eq!(
        status(&conn, &child).unwrap().failure.as_deref(),
        Some("permission_denied")
    );
    cancel_job(&conn, &parent).unwrap();
    assert_eq!(job_state(&conn, &child).unwrap(), "cancelled");
    let bodies: i64 = conn
        .query_row(
            "SELECT count(*) FROM delivery_batches WHERE job_id=? AND payload IS NOT NULL",
            [child],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bodies, 0);
}
#[test]
fn exclusions_are_rechecked_at_preparation_and_dispatch() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    let c = claim(&conn, &child);
    store_prepared_payload(&conn, &c.lease, "1", "application/json", "{}", &|| 100).unwrap();
    let session = SessionIdentity {
        source: "claude".into(),
        session_id: "fresh".into(),
    };
    set_session_excluded(&conn, &session, true).unwrap();
    assert!(validate_dispatch(&conn, &c.lease, &|| 100).is_err());
    assert!(set_session_excluded(&conn, &session, false).is_err());
    cancel_job(&conn, &parent).unwrap();
    assert!(set_session_excluded(&conn, &session, false).is_ok());
}
#[test]
fn selected_parent_membership_is_the_live_lanes_prepare_and_dispatch_authority() {
    let (_dir, conn, parent, child) = fixture();
    let member = SessionIdentity {
        source: "claude".into(),
        session_id: "fresh".into(),
    };
    adopt_session_job(&conn, &parent, &[member.clone()]).unwrap();
    assert!(
        is_session_job(&conn, &child).unwrap(),
        "older helpers must see a selected child"
    );
    let refused=conn.execute("INSERT INTO delivery_session_members(id,job_id,source,session_id,cutoff,cursor) VALUES ('unapproved-member',?,'claude','private',0,0)",[&child]).unwrap_err();
    assert!(refused
        .to_string()
        .contains("live membership must be authorized by parent"));
    let before = feed::head(&conn).unwrap();
    event(&conn, "selected-event", "fresh");
    event(&conn, "private-event", "private");
    offer(&conn, before, feed::head(&conn).unwrap()).unwrap();
    let c = claim(&conn, &child);
    assert!(c
        .batch
        .records
        .iter()
        .all(|r| r.session_id.as_deref() == Some("fresh")));
    store_prepared_payload(&conn, &c.lease, "1", "application/json", "{}", &|| 100).unwrap();
    set_job_session(&conn, &parent, &member, false).unwrap();
    assert!(
        !job_session_included(&conn, &child, &member).unwrap(),
        "old and new dispatchers must see membership revoked"
    );
    assert!(validate_dispatch(&conn, &c.lease, &|| 100).is_err());
}

#[test]
fn a_lane_created_for_an_already_selected_parent_cannot_publish_an_unselected_session() {
    let (_dir, conn, parent) = parent_fixture();
    adopt_session_job(
        &conn,
        &parent,
        &[SessionIdentity {
            source: "claude".into(),
            session_id: "fresh".into(),
        }],
    )
    .unwrap();
    let child = ensure(&conn, &parent, 0).unwrap().unwrap();
    assert!(is_session_job(&conn, &child).unwrap());
    let before = feed::head(&conn).unwrap();
    event(&conn, "selected-event", "fresh");
    event(&conn, "unselected-event", "private");
    offer(&conn, before, feed::head(&conn).unwrap()).unwrap();
    let c = claim(&conn, &child);
    assert_eq!(c.batch.records.len(), 1);
    assert_eq!(c.batch.records[0].session_id.as_deref(), Some("fresh"));
    ack(&conn, &c);
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_cursor, 0);
    assert_eq!(status(&conn, &child).unwrap().acknowledged_cursor, 0);
}
#[test]
fn an_open_capture_intent_from_another_process_is_recovered() {
    let (_dir, conn, parent, child) = fixture();
    let head = feed::head(&conn).unwrap();
    conn.execute("INSERT INTO delivery_live_ranges(job_id,feed_epoch,start,end,cursor,capture_owner) VALUES (?,?,?,-1,?,'prior-process')",params![child,head.epoch as i64,head.revision as i64,head.revision as i64]).unwrap();
    event(&conn, "crash-fresh", "fresh");
    ensure(&conn, &parent, 100).unwrap();
    let c = claim(&conn, &child);
    assert_eq!(c.batch.records[0].session_id.as_deref(), Some("fresh"));
}
#[test]
fn feed_restart_discards_urgency_positions_but_preserves_pending_wire_bodies() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    let c = claim(&conn, &child);
    store_prepared_payload(&conn, &c.lease, "1", "application/json", "{}", &|| 100).unwrap();
    let tx = write_transaction(&conn).unwrap();
    feed::restart_preserving_batches(&tx, 100).unwrap();
    tx.commit().unwrap();
    let ranges: i64 = conn
        .query_row("SELECT count(*) FROM delivery_live_ranges", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(ranges, 0);
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_cursor, 0);
    assert!(conn
        .query_row(
            "SELECT prepared IS NOT NULL FROM delivery_batches WHERE id=?",
            [c.batch.batch_id],
            |r| r.get::<_, bool>(0)
        )
        .unwrap());
}
