//! Component experiment: captured feed -> local durable receipt. The receiver
//! is synthetic; this does not prove native capture or production admission.
use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

struct Receiver {
    parent: String,
    entered: mpsc::Sender<()>,
    release: AtomicBool,
}
impl worker::Receiver for Receiver {
    fn supported_kinds(&self) -> &[&str] {
        &["session_event"]
    }
    fn supports_tombstones(&self) -> bool {
        true
    }
    fn mapping_version(&self) -> &str {
        "1"
    }
    fn prepare(
        &self,
        batch: &HistoryExportBatch,
        _: &worker::ReceiverContext<'_>,
    ) -> std::result::Result<worker::PreparedBody, worker::ReceiverFailure> {
        Ok(worker::PreparedBody {
            content_type: "application/json".into(),
            body: serde_json::to_string(batch)
                .map_err(|_| worker::ReceiverFailure::from(DeliveryFailure::InvalidPayload))?,
        })
    }
    fn send(
        &self,
        _: &PreparedPayload,
        batch: &HistoryExportBatch,
        _: &worker::ReceiverContext<'_>,
    ) -> std::result::Result<DeliveryAcknowledgment, worker::ReceiverFailure> {
        if batch.job_id == self.parent {
            let _ = self.entered.send(());
            let deadline = Instant::now() + Duration::from_secs(60);
            while !self.release.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(DeliveryAcknowledgment {
            batch_id: batch.batch_id.clone(),
            accepted_revision_ids: batch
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
        })
    }
}

#[test]
#[ignore = "writes 1.2 GB of synthetic history; run explicitly on external build storage"]
fn captured_hot_work_progresses_during_a_blocked_1_2_gb_historical_send() {
    // current_dir is the caller's selected build storage; never force /tmp.
    let directory = tempfile::Builder::new()
        .prefix("live-delivery-benchmark-")
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap();
    let path = directory.path().join("history.db");
    let conn = open_db(&path).unwrap();
    let payload = "x".repeat(1_000_000);
    {
        let evidence = test_evidence(&conn);
        evidence.execute_batch("BEGIN IMMEDIATE").unwrap();
        for n in 0..1200 {
            evidence.execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','historical',?1,42,'user','text',?2)",params![format!("historical-{n}"),payload]).unwrap();
        }
        evidence
            .execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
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
    let child = ensure(&conn, &parent, 0).unwrap().unwrap();
    let (entered, waiting) = mpsc::channel();
    let receiver = Receiver {
        parent: parent.clone(),
        entered,
        release: AtomicBool::new(false),
    };
    let receivers = worker::SingleReceiver::new("fixture", "fixture", &receiver);
    let options = |id: String| worker::DrainOptions {
        job_ids: Some(vec![id]),
        max_batches: 1,
        max_prepare_steps: 1,
        ..worker::DrainOptions::new("synthetic-worker")
    };
    std::thread::scope(|scope| {
        struct Release<'a>(&'a AtomicBool);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _release = Release(&receiver.release);
        let background = scope.spawn(|| {
            let receivers = worker::SingleReceiver::new("fixture", "fixture", &receiver);
            worker::drain(
                &path,
                &receivers,
                &options(parent.clone()),
                &worker::system_clock,
                &|| false,
            )
        });
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        let started = Instant::now();
        let ranges = capturing(&path, feed::head(&conn).unwrap(), "fixture", "fixture").unwrap();
        test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','new-session','new-event',?1,'user','text','new native-shaped synthetic capture')",[chrono::Utc::now().timestamp_millis()]).unwrap();
        captured(&path, &ranges, feed::head(&conn).unwrap()).unwrap();
        let hot = worker::drain(
            &path,
            &receivers,
            &options(child),
            &worker::system_clock,
            &|| false,
        );
        let elapsed = started.elapsed();
        let before_release = !receiver.release.load(Ordering::SeqCst);
        receiver.release.store(true, Ordering::SeqCst);
        let background = background.join().unwrap().unwrap();
        let hot = hot.unwrap();
        assert_eq!(hot.metrics.records_acknowledged, 1);
        assert!(before_release);
        assert!(elapsed < Duration::from_secs(30));
        assert_eq!(
            background.metrics.records_acknowledged, 1,
            "historical work must still progress"
        );
        assert!(
            status(&conn, &parent).unwrap().acknowledged_cursor
                <= job(&conn, &parent).unwrap().cursor
        );
        println!("synthetic_payload_bytes=1200000000 local_capture_to_receipt_ms={} historical_records_acknowledged={}",elapsed.as_millis(),background.metrics.records_acknowledged);
    });
}
