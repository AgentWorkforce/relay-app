//! Regressions from the single maintainer review, using production seals.
use super::{
    tests::{claim, event, fixture, hot},
    *,
};

fn finish(conn: &Connection, path: &std::path::Path, ids: &[i64]) {
    captured(path, ids, feed::head(conn).unwrap()).unwrap();
}
fn prepare(
    conn: &Connection,
    child: &str,
    at: i64,
    window: Option<i64>,
    scrub: &ScrubEngine,
) -> PrepareResult {
    prepare_batch_scrubbed(
        conn,
        &feed::store(conn).unwrap(),
        child,
        at,
        100,
        PublishedLimits::default(),
        hold::Intake {
            oops_window_ms: window,
            scrub,
        },
    )
    .unwrap()
}
#[test]
fn quiet_live_session_releases_held_records_after_its_last_span() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    test_evidence(&conn).execute("INSERT INTO sessions(source,session_id,last_activity_ms) VALUES ('claude','fresh',1000)", []).unwrap();
    let scrub = ScrubEngine::default_engine();
    assert!(prepare(&conn, &child, 1200, Some(500), &scrub)
        .batch_id
        .is_none());
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 0);
    assert!(prepare(&conn, &child, 1499, Some(500), &scrub)
        .batch_id
        .is_none());
    let released = prepare(&conn, &child, 1500, Some(500), &scrub);
    assert_eq!(released.scanned_records, 0);
    assert!(released.batch_id.is_some());
    let batch = claim_batch(&conn, &child, "quiet", 30000, &|| 1500)
        .unwrap()
        .unwrap();
    assert_eq!(batch.batch.records.len(), 1);
    assert_eq!(batch.batch.records[0].session_id.as_deref(), Some("fresh"));
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_cursor, 0);
}
#[test]
fn no_op_and_failed_capture_boundaries_close_without_new_capture() {
    let (dir, conn, parent, child) = fixture();
    let path = dir.path().join("history.db");
    let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
    finish(&conn, &path, &ids);
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 0);
    // An error may follow a committed prefix. Closing it must keep that prefix.
    let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
    event(&conn, "partial-before-error", "fresh");
    finish(&conn, &path, &ids);
    assert_eq!(
        claim(&conn, &child).batch.records[0].session_id.as_deref(),
        Some("fresh")
    );
}
#[test]
fn failed_seal_recovers_on_same_process_boundary_and_process_replacement() {
    for restart in [false, true] {
        let (dir, conn, parent, child) = fixture();
        let path = dir.path().join("history.db");
        let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
        event(&conn, "committed-before-lost-seal", "fresh");
        let locked = write_transaction(&conn).unwrap();
        assert!(captured(&path, &ids, feed::head(&conn).unwrap()).is_err());
        drop(locked);
        if restart {
            // The replacement nonce is the only process-specific difference.
            conn.execute(
                "UPDATE delivery_live_ranges SET capture_owner='departed-process'",
                [],
            )
            .unwrap();
            drop(conn);
            let conn = open_db(&path).unwrap();
            ensure(&conn, &parent, 100).unwrap();
            assert_eq!(
                claim(&conn, &child).batch.records[0].session_id.as_deref(),
                Some("fresh")
            );
        } else {
            let next = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
            finish(&conn, &path, &next);
            assert_eq!(
                claim(&conn, &child).batch.records[0].session_id.as_deref(),
                Some("fresh")
            );
        }
    }
}
#[test]
fn adjacent_spans_coalesce_but_unobserved_history_is_never_bridged() {
    let (dir, conn, parent, child) = fixture();
    let path = dir.path().join("history.db");
    for n in 0..50 {
        let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
        event(&conn, &format!("live-{n}"), "fresh");
        finish(&conn, &path, &ids);
    }
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 1);
    event(&conn, "unobserved-history", "old");
    let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
    event(&conn, "newest-live", "newest");
    finish(&conn, &path, &ids);
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 2);
    assert_eq!(
        claim(&conn, &child).batch.records[0].session_id.as_deref(),
        Some("newest")
    );
}
#[test]
fn exclusions_also_apply_before_preparation_with_a_new_range() {
    let (dir, conn, _parent, child) = fixture();
    set_session_excluded(
        &conn,
        &SessionIdentity {
            source: "claude".into(),
            session_id: "fresh".into(),
        },
        true,
    )
    .unwrap();
    let path = dir.path().join("history.db");
    let ids = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
    event(&conn, "excluded-before-prepare", "fresh");
    finish(&conn, &path, &ids);
    assert!(prepare_batch(&conn, &child, 0).unwrap().batch_id.is_none());
    assert!(claim_batch(&conn, &child, "excluded", 30000, &|| 100)
        .unwrap()
        .is_none());
}

#[test]
fn quiet_lane_retries_quarantine_with_a_new_scrubber_without_a_new_span() {
    let (_dir, conn, parent, child) = fixture();
    hot(&conn);
    let panics = crate::history::scrub::testing::panic_on(
        "old-panicking-engine",
        "synthetic",
        "unused",
        "unused",
    );
    let quarantined = prepare(&conn, &child, 0, None, &panics);
    assert!(quarantined.batch_id.is_none());
    assert_eq!(summary(&conn, &parent).unwrap().unwrap().queued_ranges, 0);
    let retried = prepare(&conn, &child, 1, None, &ScrubEngine::default_engine());
    assert_eq!(retried.scanned_records, 0);
    assert!(retried.batch_id.is_some());
    assert_eq!(
        claim_batch(&conn, &child, "repaired", 30000, &|| 100)
            .unwrap()
            .unwrap()
            .batch
            .records
            .len(),
        1
    );
    assert_eq!(status(&conn, &parent).unwrap().acknowledged_cursor, 0);
}
