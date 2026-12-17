//! A session the receiver refuses is set aside on its own: the other and
//! later sessions keep uploading, its records stay stored, and it is tried
//! again unattended, at most once per wait, until the receiver takes it.
use agent_relay_desktop_core::history::delivery::refused::{
    refusal_reason, refused_sessions, RefusedSession,
};
use agent_relay_desktop_core::history::delivery::worker::*;
use agent_relay_desktop_core::history::delivery::*;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;

const HOUR_MS: i64 = 3_600_000;
const CODE: &str = "capture_policy_session_predates_policy";
const REFUSED: &str = "both";
/// An acquisition hold: the session waits for its ownership to settle.
const OWNERSHIP: &str = "session_ownership_pending";

struct Fixture {
    directory: tempfile::TempDir,
    conn: Connection,
    job_id: String,
}
impl Fixture {
    fn path(&self) -> PathBuf {
        self.directory.path().join("history.db")
    }
    fn add_session(&self, session: &str) {
        let evidence = Connection::open(self.path()).unwrap();
        evidence.execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude',?1,?1,42,'user','text',?1)", params![session]).unwrap();
    }
    fn status(&self) -> DeliveryStatus {
        status(&self.conn, &self.job_id).unwrap()
    }
    fn refused(&self) -> Vec<RefusedSession> {
        refused_sessions(&self.conn, &self.job_id).unwrap()
    }
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let conn = open_db(&directory.path().join("history.db")).unwrap();
    let config = DeliveryJobConfig {
        destination_id: "fixture".into(),
        instance_id: "one".into(),
        account_id: "fixture-account".into(),
        mapping_version: "1".into(),
        selection: ExportSelection {
            all_sources: false,
            sources: vec!["claude".into()],
            kinds: vec!["session_event".into()],
            ..ExportSelection::default()
        },
        limits: DeliveryLimits::default(),
    };
    let job_id = create_job(&conn, &config, 0).unwrap().job_id;
    let fixture = Fixture {
        directory,
        conn,
        job_id,
    };
    for session in ["local-only", REFUSED, "remote-only"] {
        fixture.add_session(session);
    }
    fixture
}

/// A receiver that refuses every batch holding the refused session, as the
/// relayhistory destination does after a 422, until it is told to accept.
#[derive(Default)]
struct Refusing {
    accept: AtomicBool,
    /// Fails every batch as transient, as before any refusal.
    down: AtomicBool,
    /// Refuses every batch, holding each session in it, with one code.
    all: AtomicBool,
    /// Names a session that is in no batch, and accepts the rest.
    misnamed: AtomicBool,
    /// With `misnamed`, says it settled every record of the batch.
    settles_all: AtomicBool,
    /// Also holds `remote-only` for ownership in the refusal's hold.
    mixed: AtomicBool,
    /// The sessions of every batch sent, in order.
    sent: Mutex<Vec<Vec<String>>>,
}
impl Refusing {
    fn attempts_of_refused(&self) -> usize {
        let sent = self.sent.lock().unwrap();
        sent.iter()
            .filter(|sessions| sessions.iter().any(|session| session == REFUSED))
            .count()
    }
    fn delivered(&self, session: &str) -> bool {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .any(|sessions| sessions.iter().any(|sent| sent == session))
    }
}
impl Receiver for Refusing {
    fn mapping_version(&self) -> &str {
        "1"
    }
    fn supported_kinds(&self) -> &[&str] {
        &["session_event"]
    }
    fn supports_tombstones(&self) -> bool {
        true
    }
    fn prepare(
        &self,
        batch: &HistoryExportBatch,
        _ctx: &ReceiverContext<'_>,
    ) -> Result<PreparedBody, ReceiverFailure> {
        Ok(PreparedBody {
            content_type: "application/json".into(),
            body: serde_json::to_string(&batch.records).unwrap(),
        })
    }
    fn send(
        &self,
        _payload: &PreparedPayload,
        batch: &HistoryExportBatch,
        _ctx: &ReceiverContext<'_>,
    ) -> Result<DeliveryAcknowledgment, ReceiverFailure> {
        let mut sessions = batch
            .records
            .iter()
            .filter_map(|record| record.session_id.clone())
            .collect::<Vec<_>>();
        sessions.dedup();
        if self.down.load(SeqCst) {
            return Err(DeliveryFailure::Transient.into());
        }
        let refused = sessions.iter().any(|session| session == REFUSED);
        self.sent.lock().unwrap().push(sessions.clone());
        let held = |session: &str, reason: String| HeldSession {
            source: "claude".into(),
            session_id: session.into(),
            reason,
        };
        if self.all.load(SeqCst) && !self.accept.load(SeqCst) {
            return Err(ReceiverFailure {
                hold: Some(
                    sessions
                        .iter()
                        .map(|session| held(session, refusal_reason(Some(CODE))))
                        .collect(),
                ),
                ..DeliveryFailure::ReceiverRejected.into()
            });
        }
        if refused && self.misnamed.load(SeqCst) && !self.accept.load(SeqCst) {
            // A refusal naming no session of the batch, carrying what the
            // receiver accepted of it on the way.
            let settled = batch
                .records
                .iter()
                .filter(|record| {
                    self.settles_all.load(SeqCst) || record.session_id.as_deref() != Some(REFUSED)
                })
                .map(|record| record.revision_id.clone())
                .collect();
            return Err(ReceiverFailure {
                hold: Some(vec![held("elsewhere", refusal_reason(Some(CODE)))]),
                settled,
                ..DeliveryFailure::ReceiverRejected.into()
            });
        }
        if refused && !self.accept.load(SeqCst) {
            let mut hold = vec![held(REFUSED, refusal_reason(Some(CODE)))];
            if self.mixed.load(SeqCst) {
                hold.push(held("remote-only", OWNERSHIP.into()));
            }
            return Err(ReceiverFailure {
                hold: Some(hold),
                ..DeliveryFailure::ReceiverRejected.into()
            });
        }
        Ok(DeliveryAcknowledgment {
            batch_id: batch.batch_id.clone(),
            accepted_revision_ids: batch
                .records
                .iter()
                .map(|record| record.revision_id.clone())
                .collect(),
            unsupported_revision_ids: vec![],
            suppressed_revision_ids: vec![],
            rejected_revision_ids: vec![],
            isolation_frontier: vec![],
            acceptance_level: AcceptanceLevel::Durable,
        })
    }
}

/// One drain with the clock `ahead_ms` past `start`.
fn drain_at(path: &Path, receiver: &Refusing, start: i64, ahead_ms: i64) {
    let receivers = SingleReceiver::new("fixture", "one", receiver);
    let clock = move || start + ahead_ms;
    drain(
        path,
        &receivers,
        &DrainOptions::new("worker"),
        &clock,
        &|| false,
    )
    .unwrap();
}

fn assert_refused_once(fixture: &Fixture, attempts: i64) {
    let refused = fixture.refused();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].session_id, REFUSED);
    assert_eq!(refused[0].reason, CODE);
    assert_eq!(refused[0].attempts, attempts);
}

#[test]
fn one_refused_session_never_stops_the_others_and_keeps_its_records() {
    let fixture = fixture();
    let receiver = Refusing::default();
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert!(receiver.delivered("local-only"));
    assert!(receiver.delivered("remote-only"));
    assert_refused_once(&fixture, 1);
    assert_eq!(fixture.refused()[0].records, 1);
    let status = fixture.status();
    assert_ne!(status.state, "blocked");
    assert_eq!(status.acknowledged_records, 2);

    // A later session uploads while the refused one waits.
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 4);
    assert!(receiver.delivered("later"));
    assert_eq!(fixture.status().acknowledged_records, 3);
    assert_refused_once(&fixture, 1);
    assert_eq!(fixture.refused()[0].records, 1);
    assert_eq!(receiver.attempts_of_refused(), 1);
}

#[test]
fn a_refused_session_recovers_unattended_after_its_wait() {
    let fixture = fixture();
    let receiver = Refusing::default();
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_refused_once(&fixture, 1);
    receiver.accept.store(true, SeqCst);
    // The receiver would take it now, but its wait has not passed.
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 2);
    assert_eq!(receiver.attempts_of_refused(), 1);
    assert_refused_once(&fixture, 1);
    // Once it has, a drain tries it again and it is delivered, with no
    // click and no update.
    drain_at(&fixture.path(), &receiver, start, HOUR_MS + 1);
    assert_eq!(receiver.attempts_of_refused(), 2);
    assert!(fixture.refused().is_empty());
    let status = fixture.status();
    assert_eq!(status.acknowledged_records, 3);
    assert_ne!(status.state, "blocked");
}

#[test]
fn a_session_a_receiver_keeps_refusing_is_tried_at_most_once_per_wait() {
    let fixture = fixture();
    let receiver = Refusing::default();
    let start = system_clock();
    // Drain every five minutes for two days, across restarts of the
    // worker: each drain is a new one over the same store.
    let mut ahead = 0;
    let mut tries = Vec::new();
    while ahead <= 48 * HOUR_MS {
        let before = receiver.attempts_of_refused();
        drain_at(&fixture.path(), &receiver, start, ahead);
        if receiver.attempts_of_refused() > before {
            assert_eq!(receiver.attempts_of_refused(), before + 1, "at {ahead}");
            tries.push(ahead);
        }
        ahead += 5 * 60_000;
    }
    // Waits grow from about an hour, doubling, jittered by at most a tenth,
    // up to about a day.
    let waits = tries
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect::<Vec<_>>();
    assert!(waits.len() >= 5, "{tries:?}");
    for (index, wait) in waits.iter().enumerate() {
        let full = (HOUR_MS << index.min(5)).min(24 * HOUR_MS);
        assert!(*wait >= full * 9 / 10, "wait {index} was {wait}");
        assert!(*wait <= full + 5 * 60_000, "wait {index} was {wait}");
    }
    assert_refused_once(&fixture, tries.len() as i64);
    assert_eq!(fixture.refused()[0].records, 1);
    assert!(receiver.delivered("local-only"));
    assert!(receiver.delivered("remote-only"));
}

#[test]
fn a_job_an_older_build_blocked_on_a_refusal_recovers_on_upgrade() {
    let fixture = fixture();
    let start = system_clock();
    // An older build blocked the whole job, and its batch of every
    // session, on the refusal.
    let down = Refusing::default();
    down.down.store(true, SeqCst);
    drain_at(&fixture.path(), &down, start, 0);
    // That build had already spent its one retry.
    retry_job_for_build(&fixture.conn, &fixture.job_id, "0.1.0", None).unwrap();
    fixture
        .conn
        .execute_batch(&format!(
            "UPDATE delivery_batches SET state='blocked';
             UPDATE delivery_jobs SET state='blocked',failure='receiver_rejected' WHERE id='{}';",
            fixture.job_id
        ))
        .unwrap();
    assert_eq!(fixture.status().acknowledged_records, 0);
    // It stays blocked under that build, so nothing is tried.
    retry_job_for_build(&fixture.conn, &fixture.job_id, "0.1.0", None).unwrap();
    assert_eq!(fixture.status().state, "blocked");

    // The first run of this build retries it once, and the refusal now sets
    // the session aside instead of blocking the job.
    retry_job_for_build(&fixture.conn, &fixture.job_id, "0.2.0", None).unwrap();
    fixture.add_session("later");
    let receiver = Refusing::default();
    drain_at(&fixture.path(), &receiver, start, HOUR_MS);
    assert!(receiver.delivered("later"));
    assert_refused_once(&fixture, 1);
    assert_ne!(fixture.status().state, "blocked");
    assert_eq!(fixture.status().acknowledged_records, 3);
}

/// A receiver refusing every session with one code trips the whole-receiver
/// breaker: across the job it is asked at most once per wait (one session
/// as the probe), nothing new is sent meanwhile, the status names the
/// refusal instead of being up to date, and once it accepts everything
/// uploads unattended.
#[test]
fn a_receiver_refusing_everything_is_asked_at_most_once_per_interval_and_recovers_whole() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.all.store(true, SeqCst);
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_eq!(receiver.sent.lock().unwrap().len(), 1);
    assert_eq!(fixture.refused().len(), 3, "{:?}", fixture.refused());
    assert_eq!(
        refusing_all(&fixture.conn, &fixture.job_id)
            .unwrap()
            .as_deref(),
        Some(CODE)
    );
    assert_ne!(fixture.status().state, "blocked");
    fixture.add_session("later");
    // Drain every five minutes for two days: every request, probe or not,
    // is at least most of a wait after the one before it.
    let mut ahead = 5 * 60_000;
    let mut requests = vec![0];
    while ahead <= 48 * HOUR_MS {
        let before = receiver.sent.lock().unwrap().len();
        drain_at(&fixture.path(), &receiver, start, ahead);
        let after = receiver.sent.lock().unwrap().len();
        assert!(
            after <= before + 1,
            "{} requests at {ahead}",
            after - before
        );
        if after > before {
            requests.push(ahead);
        }
        assert!(
            !receiver.delivered("later"),
            "a new session was sent at {ahead}"
        );
        assert!(refusing_all(&fixture.conn, &fixture.job_id)
            .unwrap()
            .is_some());
        assert_ne!(fixture.status().state, "blocked");
        ahead += 5 * 60_000;
    }
    assert!(requests.len() >= 4, "{requests:?}");
    for pair in requests.windows(2) {
        assert!(pair[1] - pair[0] >= HOUR_MS * 9 / 10, "{requests:?}");
    }
    assert_eq!(fixture.status().acknowledged_records, 0);

    // The receiver accepts again: the next probe is taken and every held
    // session and the new one upload with no click.
    receiver.accept.store(true, SeqCst);
    let last = *requests.last().unwrap();
    drain_at(&fixture.path(), &receiver, start, last + 25 * HOUR_MS);
    drain_at(&fixture.path(), &receiver, start, last + 25 * HOUR_MS + 1);
    assert!(fixture.refused().is_empty(), "{:?}", fixture.refused());
    assert!(refusing_all(&fixture.conn, &fixture.job_id)
        .unwrap()
        .is_none());
    assert!(receiver.delivered("later"));
    let status = fixture.status();
    assert_eq!(status.acknowledged_records, 4);
    assert_eq!(status.held_records, 0);
    assert_ne!(status.state, "blocked");
}

/// A refusal whose hold names no session of the batch never blocks the
/// job: the sessions the receiver did not settle are refused instead, and
/// the rest, and later sessions, still deliver.
#[test]
fn a_refusal_naming_no_record_of_the_batch_refuses_its_unsettled_sessions_and_others_deliver() {
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.misnamed.store(true, SeqCst);
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_refused_once(&fixture, 1);
    let status = fixture.status();
    assert_ne!(status.state, "blocked");
    assert_eq!(status.acknowledged_records, 2);
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 4);
    assert!(receiver.delivered("later"));
    assert_eq!(fixture.status().acknowledged_records, 3);
    assert_refused_once(&fixture, 1);
    receiver.accept.store(true, SeqCst);
    drain_at(&fixture.path(), &receiver, start, HOUR_MS + 1);
    assert!(fixture.refused().is_empty());
    assert_eq!(fixture.status().acknowledged_records, 4);
}

/// A hold naming one session as refused and another as waiting for
/// ownership is split: the refused one waits on its retry schedule, the
/// other is held for ownership as such, and the rest still deliver.
#[test]
fn a_hold_mixing_ownership_and_refusal_splits_and_others_deliver() {
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.mixed.store(true, SeqCst);
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_refused_once(&fixture, 1);
    let status = fixture.status();
    assert_ne!(status.state, "blocked");
    assert_eq!(status.acknowledged_records, 1);
    assert_eq!(status.held_records, 2);
    let ownership: Vec<(String, String)> = fixture
        .conn
        .prepare("SELECT held_session, held_reason FROM delivery_batches WHERE job_id=? AND held_reason=?")
        .unwrap()
        .query_map(params![fixture.job_id, OWNERSHIP], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        ownership,
        [("remote-only".to_string(), OWNERSHIP.to_string())]
    );
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 4);
    assert!(receiver.delivered("later"));
    assert_eq!(fixture.status().acknowledged_records, 2);
    assert_refused_once(&fixture, 1);
}

/// A refusal that names no session of the batch and leaves nothing of it
/// unsettled refuses nothing: the batch is retried with the usual backoff,
/// never blocked on the refusal, and delivers once the receiver takes it.
#[test]
fn a_refusal_leaving_nothing_unsettled_retries_and_never_blocks() {
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.misnamed.store(true, SeqCst);
    receiver.settles_all.store(true, SeqCst);
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert!(fixture.refused().is_empty(), "{:?}", fixture.refused());
    let status = fixture.status();
    assert_ne!(status.state, "blocked");
    assert_ne!(status.failure.as_deref(), Some("receiver_rejected"));
    receiver.accept.store(true, SeqCst);
    drain_at(&fixture.path(), &receiver, start, HOUR_MS);
    let status = fixture.status();
    assert_eq!(status.acknowledged_records, 3);
    assert_ne!(status.state, "blocked");
}
