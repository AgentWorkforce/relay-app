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
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::SeqCst};
use std::sync::Mutex;

const HOUR_MS: i64 = 3_600_000;
const CODE: &str = "capture_policy_session_predates_policy";
/// A code a receiver refusing everything gives: none this build knows.
const ALL_CODE: &str = "payload_invalid";
const REFUSED: &str = "both";
/// A second old session, refused with `also_refused`.
const REFUSED_TOO: &str = "both-2";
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
    let fixture = fixture_with(DeliveryLimits::default());
    for session in ["local-only", REFUSED, "remote-only"] {
        fixture.add_session(session);
    }
    fixture
}

/// A job with `limits` and an empty journal.
fn fixture_with(limits: DeliveryLimits) -> Fixture {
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
        limits,
    };
    let job_id = create_job(&conn, &config, 0).unwrap().job_id;
    Fixture {
        directory,
        conn,
        job_id,
    }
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
    /// Answers a batch of the refused session with a transient failure and
    /// a Retry-After of three hours.
    stalls: AtomicBool,
    /// While a batch of the refused session is in flight, another attempt
    /// records a refusal of it in this store for `job`.
    race: Mutex<Option<(PathBuf, String)>>,
    /// Also refuses `REFUSED_TOO`, as a receiver refusing old sessions does.
    also_refused: AtomicBool,
    /// With a refusal, settles the records of the sessions it does not refuse.
    settles_others: AtomicBool,
    /// Refuses every `old` session with this code, as a capture policy
    /// refuses sessions older than itself, and takes the rest.
    old_code: Mutex<Option<String>>,
    /// The sessions of every batch sent, in order.
    sent: Mutex<Vec<Vec<String>>>,
    /// The id of every batch of the refused session sent, in order.
    refused_batches: Mutex<Vec<String>>,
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
        if refused {
            self.refused_batches
                .lock()
                .unwrap()
                .push(batch.batch_id.clone());
            if self.stalls.load(SeqCst) {
                return Err(ReceiverFailure {
                    retry_after_ms: Some(3 * HOUR_MS),
                    ..DeliveryFailure::Transient.into()
                });
            }
            if let Some((path, job_id)) = self.race.lock().unwrap().take() {
                Connection::open(path).unwrap().execute(
                    "INSERT INTO delivery_refused_sessions(job_id,source,session_id,reason,attempts,first_refused_ms,next_attempt_ms,inflight_batch) VALUES (?1,'claude',?2,?3,1,0,?4,'elsewhere')",
                    params![job_id, REFUSED, refusal_reason(Some(CODE)), system_clock() + HOUR_MS],
                ).unwrap();
            }
        }
        let held = |session: &str, reason: String| HeldSession {
            source: "claude".into(),
            session_id: session.into(),
            reason,
        };
        let old_code = self.old_code.lock().unwrap().clone();
        let old = |session: &String| session.starts_with("old");
        if let Some(code) = old_code.filter(|_| sessions.iter().any(old)) {
            let settled = batch
                .records
                .iter()
                .filter(|record| !record.session_id.as_ref().is_some_and(old))
                .map(|record| record.revision_id.clone())
                .collect();
            return Err(ReceiverFailure {
                hold: Some(
                    sessions
                        .iter()
                        .filter(|session| old(session))
                        .map(|session| held(session, refusal_reason(Some(&code))))
                        .collect(),
                ),
                settled,
                ..DeliveryFailure::ReceiverRejected.into()
            });
        }
        if self.all.load(SeqCst) && !self.accept.load(SeqCst) {
            return Err(ReceiverFailure {
                hold: Some(
                    sessions
                        .iter()
                        .map(|session| held(session, refusal_reason(Some(ALL_CODE))))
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
        let refuses = |session: &String| {
            session == REFUSED || (self.also_refused.load(SeqCst) && session == REFUSED_TOO)
        };
        if self.also_refused.load(SeqCst)
            && sessions.iter().any(refuses)
            && !self.accept.load(SeqCst)
        {
            let settled = batch
                .records
                .iter()
                .filter(|record| {
                    self.settles_others.load(SeqCst)
                        && !record.session_id.as_ref().is_some_and(refuses)
                })
                .map(|record| record.revision_id.clone())
                .collect();
            return Err(ReceiverFailure {
                hold: Some(
                    sessions
                        .iter()
                        .filter(|session| refuses(session))
                        .map(|session| held(session, refusal_reason(Some(CODE))))
                        .collect(),
                ),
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

/// One drain with the clock `ahead_ms` past `start`, a millisecond on with
/// every read, as a real clock moves during a drain.
fn drain_at(path: &Path, receiver: &Refusing, start: i64, ahead_ms: i64) {
    let receivers = SingleReceiver::new("fixture", "one", receiver);
    let tick = AtomicI64::new(0);
    let clock = move || start + ahead_ms + tick.fetch_add(1, SeqCst);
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

/// A receiver refusing every session with one code, across two sends that
/// take nothing, trips the whole-receiver breaker: across the job it is
/// asked at most once per wait of about an hour that never grows (a new
/// session as the probe when there is one, else a refused one), the status
/// names the refusal instead of being up to date, and once it accepts
/// everything uploads unattended.
#[test]
fn a_receiver_refusing_everything_is_asked_at_most_once_per_interval_and_recovers_whole() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.all.store(true, SeqCst);
    let start = system_clock();
    let refusing = || refusing_all(&fixture.conn, &fixture.job_id).unwrap();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_eq!(receiver.sent.lock().unwrap().len(), 1);
    assert_eq!(fixture.refused().len(), 3, "{:?}", fixture.refused());
    // One send that took nothing is not yet evidence about the receiver,
    // nor are two.
    assert_eq!(refusing(), None);
    fixture.add_session("earlier");
    drain_at(&fixture.path(), &receiver, start, 2 * 60_000);
    assert_eq!(refusing(), None);
    // A third send, of a new session, that takes nothing is.
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, 5 * 60_000);
    assert!(receiver.delivered("later"));
    assert_eq!(refusing().as_deref(), Some(ALL_CODE));
    assert_ne!(fixture.status().state, "blocked");
    fixture.add_session("later-2");
    // Drain every five minutes for two days: every request, probe or not,
    // is most of an hour after the one before it, and never much more.
    let mut ahead = 10 * 60_000;
    let mut requests = vec![5 * 60_000];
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
        assert!(refusing().is_some(), "at {ahead}");
        assert_ne!(fixture.status().state, "blocked");
        ahead += 5 * 60_000;
    }
    // The first probe was the new session, not an old refused one.
    assert_eq!(
        receiver.sent.lock().unwrap()[3],
        vec!["later-2".to_string()]
    );
    assert!(requests.len() >= 40, "{requests:?}");
    for pair in requests.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap >= HOUR_MS * 9 / 10, "{requests:?}");
        assert!(gap <= HOUR_MS + 5 * 60_000, "{requests:?}");
    }
    assert_eq!(fixture.status().acknowledged_records, 0);

    // The receiver accepts again: the next probe is taken and every held
    // session uploads with no click.
    receiver.accept.store(true, SeqCst);
    let last = *requests.last().unwrap();
    drain_at(&fixture.path(), &receiver, start, last + HOUR_MS + 1);
    drain_at(&fixture.path(), &receiver, start, last + HOUR_MS + 2);
    assert!(fixture.refused().is_empty(), "{:?}", fixture.refused());
    assert_eq!(refusing(), None);
    let status = fixture.status();
    assert_eq!(status.acknowledged_records, 6);
    assert_eq!(status.held_records, 0);
    assert_ne!(status.state, "blocked");
}

/// A receiver that refuses old sessions with one code but takes the rest
/// (as `capture_policy_session_predates_policy` does) is never taken for
/// one refusing everything: later sessions upload in one pass and the old
/// ones keep their own schedules.
#[test]
fn old_sessions_refused_with_one_code_never_hold_new_ones() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture();
    for session in [REFUSED_TOO, "fifth"] {
        fixture.add_session(session);
    }
    let receiver = Refusing::default();
    receiver.also_refused.store(true, SeqCst);
    receiver.settles_others.store(true, SeqCst);
    let start = system_clock();
    let refusing = || refusing_all(&fixture.conn, &fixture.job_id).unwrap();
    let attempts = |fixture: &Fixture| {
        let mut refused = fixture
            .refused()
            .into_iter()
            .map(|session| (session.session_id, session.attempts))
            .collect::<Vec<_>>();
        refused.sort();
        refused
    };
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_eq!(refusing(), None);
    assert_eq!(fixture.status().acknowledged_records, 3);
    assert_eq!(
        attempts(&fixture),
        vec![(REFUSED.to_string(), 1), (REFUSED_TOO.to_string(), 1)]
    );
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, 5 * 60_000);
    assert!(receiver.delivered("later"));
    assert_eq!(refusing(), None);
    // Each old session's own attempt is refused again, alone: a retry is no
    // evidence the receiver refuses everything.
    drain_at(&fixture.path(), &receiver, start, HOUR_MS + 60_000);
    assert_eq!(refusing(), None);
    assert_eq!(
        attempts(&fixture),
        vec![(REFUSED.to_string(), 2), (REFUSED_TOO.to_string(), 2)]
    );
    fixture.add_session("later-2");
    drain_at(&fixture.path(), &receiver, start, HOUR_MS + 2 * 60_000);
    assert!(receiver.delivered("later-2"));
    assert_eq!(refusing(), None);
    assert_eq!(fixture.status().acknowledged_records, 5);
}

/// A journal that starts with many old sessions the receiver refuses one by
/// one, each in its own batch, then new sessions it takes: the new sessions,
/// and one added later, upload within one whole wait, never an hour per old
/// session, and the job is never reported refused whole once one is taken.
fn old_sessions_first_never_hold_the_new_ones(code: &str) {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture_with(DeliveryLimits {
        max_batch_records: 1,
        ..DeliveryLimits::default()
    });
    let old = (1..=50).map(|n| format!("old{n:02}")).collect::<Vec<_>>();
    let good = (1..=5).map(|n| format!("good{n}")).collect::<Vec<_>>();
    fixture.add_session("local-only");
    for session in old.iter().chain(&good) {
        fixture.add_session(session);
    }
    let receiver = Refusing::default();
    *receiver.old_code.lock().unwrap() = Some(code.to_string());
    let start = system_clock();
    let refusing = || refusing_all(&fixture.conn, &fixture.job_id).unwrap();
    let mut good_at = None;
    let mut later_at = None;
    for step in 0..=24 {
        let at = step * 5 * 60_000;
        drain_at(&fixture.path(), &receiver, start, at);
        if step == 0 {
            fixture.add_session("later");
        }
        if good_at.is_none() && good.iter().all(|session| receiver.delivered(session)) {
            good_at = Some(at);
        }
        if later_at.is_none() && receiver.delivered("later") {
            later_at = Some(at);
        }
        if good.iter().any(|session| receiver.delivered(session)) {
            assert_eq!(
                refusing(),
                None,
                "refused whole after a good session, at {at}"
            );
        }
    }
    let good_at = good_at.expect("the good sessions were not delivered in 2h");
    let later_at = later_at.expect("later was not delivered in 2h");
    assert!(good_at <= HOUR_MS, "good sessions waited {good_at} ms");
    assert!(
        later_at <= HOUR_MS + 5 * 60_000,
        "later waited {later_at} ms"
    );
    assert_eq!(fixture.status().acknowledged_records, 7);
    // Every old session is still kept, on its own schedule.
    assert_eq!(fixture.refused().len(), old.len());
}

#[test]
fn many_old_sessions_refused_as_predating_the_policy_never_hold_the_new_ones() {
    old_sessions_first_never_hold_the_new_ones(CODE);
}

#[test]
fn many_old_sessions_refused_with_an_unknown_code_never_hold_the_new_ones() {
    old_sessions_first_never_hold_the_new_ones(ALL_CODE);
}

/// A receiver refusing every session of a backlog of many batches is taken
/// for one refusing everything once it refuses the newest: each batch is
/// asked about once, then one attempt per hour, new sessions included.
#[test]
fn a_backlog_refused_whole_trips_once_the_newest_is_refused() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture_with(DeliveryLimits {
        max_batch_records: 1,
        ..DeliveryLimits::default()
    });
    for n in 0..20 {
        fixture.add_session(&format!("backlog-{n:02}"));
    }
    let receiver = Refusing::default();
    receiver.all.store(true, SeqCst);
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_eq!(receiver.sent.lock().unwrap().len(), 20);
    assert_eq!(
        refusing_all(&fixture.conn, &fixture.job_id)
            .unwrap()
            .as_deref(),
        Some(ALL_CODE)
    );
    for step in 1..=72 {
        if step % 6 == 0 {
            fixture.add_session(&format!("later-{step}"));
        }
        drain_at(&fixture.path(), &receiver, start, step * 5 * 60_000);
    }
    // Six hours: about one attempt an hour, never one per new session.
    let sent = receiver.sent.lock().unwrap().len();
    assert!((25..=27).contains(&sent), "{sent} requests");
    assert_eq!(fixture.status().acknowledged_records, 0);
}

/// Taken for a receiver refusing everything, a job whose receiver takes a
/// new session at the next attempt goes on at once; the sessions it refused
/// keep their own schedules.
#[test]
fn a_new_session_taken_while_refused_whole_clears_the_refusal() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.all.store(true, SeqCst);
    let start = system_clock();
    let refusing = || refusing_all(&fixture.conn, &fixture.job_id).unwrap();
    drain_at(&fixture.path(), &receiver, start, 0);
    fixture.add_session("earlier");
    drain_at(&fixture.path(), &receiver, start, 2 * 60_000);
    fixture.add_session("later");
    drain_at(&fixture.path(), &receiver, start, 5 * 60_000);
    assert_eq!(refusing().as_deref(), Some(ALL_CODE));
    // Repaired for new sessions only.
    receiver.all.store(false, SeqCst);
    fixture.add_session("later-2");
    drain_at(&fixture.path(), &receiver, start, 30 * 60_000);
    assert!(!receiver.delivered("later-2"), "sent before the wait");
    drain_at(
        &fixture.path(),
        &receiver,
        start,
        5 * 60_000 + HOUR_MS + 60_000,
    );
    assert!(receiver.delivered("later-2"));
    assert_eq!(refusing(), None);
    // The others were due on their own schedules too: those the receiver
    // takes now go, the one it still refuses waits longer.
    assert_refused_once(&fixture, 2);
    assert_eq!(fixture.status().acknowledged_records, 5);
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

/// Only the session's scheduled attempt ends its refusal. A batch that was
/// already in flight when another attempt was refused carries records the
/// receiver takes, yet the refusal stands until its wait is over.
#[test]
fn only_the_scheduled_attempt_ends_a_refusal() {
    let fixture = fixture();
    let receiver = Refusing::default();
    receiver.accept.store(true, SeqCst);
    let store: String = fixture
        .conn
        .query_row(
            "SELECT file FROM pragma_database_list WHERE name='main'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    *receiver.race.lock().unwrap() = Some((store.into(), fixture.job_id.clone()));
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_eq!(fixture.status().acknowledged_records, 3);
    assert_refused_once(&fixture, 1);
    // With nothing of it left to try, it is forgotten once its wait is over.
    drain_at(&fixture.path(), &receiver, start, 2 * HOUR_MS);
    assert!(fixture.refused().is_empty());
}

/// A session's attempt that the receiver answers with a Retry-After longer
/// than the refusal's wait stays its one attempt: no later batch of the
/// session replaces it, and it is sent first once the receiver takes it.
#[test]
fn an_attempt_waiting_on_retry_after_is_never_replaced() {
    let fixture = fixture();
    let receiver = Refusing::default();
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_refused_once(&fixture, 1);
    // A later record of the refused session waits in a batch of its own.
    let evidence = Connection::open(fixture.path()).unwrap();
    evidence.execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude',?1,'both-2',43,'user','text','two')", params![REFUSED]).unwrap();
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 4);
    assert_eq!(fixture.refused()[0].records, 2);
    assert_eq!(receiver.attempts_of_refused(), 1);

    receiver.stalls.store(true, SeqCst);
    drain_at(&fixture.path(), &receiver, start, 2 * HOUR_MS);
    assert_eq!(receiver.attempts_of_refused(), 2);
    let attempt = receiver.refused_batches.lock().unwrap()[1].clone();

    receiver.stalls.store(false, SeqCst);
    receiver.accept.store(true, SeqCst);
    drain_at(&fixture.path(), &receiver, start, 5 * HOUR_MS + 60_000);
    assert_eq!(receiver.refused_batches.lock().unwrap()[2], attempt);
    assert!(fixture.refused().is_empty());
    assert_eq!(fixture.status().acknowledged_records, 4);
}

/// A renumbered feed replays every session from the start: a refusal waited
/// on batches that are gone, so the replay asks about the session at once.
#[test]
fn a_renumbering_asks_about_a_refused_session_again() {
    let fixture = fixture();
    let receiver = Refusing::default();
    let start = system_clock();
    drain_at(&fixture.path(), &receiver, start, 0);
    assert_refused_once(&fixture, 1);
    fixture
        .conn
        .execute("UPDATE delivery_origin SET feed_epoch=feed_epoch+7919", [])
        .unwrap();
    receiver.accept.store(true, SeqCst);
    drain_at(&fixture.path(), &receiver, start, HOUR_MS / 4);
    assert_eq!(receiver.attempts_of_refused(), 2);
    assert!(fixture.refused().is_empty());
    assert_ne!(fixture.status().state, "blocked");
}

/// A receiver that refuses every batch holding an old session, holding the
/// old ones and settling the rest, and takes every other batch. It records
/// the minute and session of each send and whether it was taken.
struct OldRefuser(Mutex<Vec<(i64, String, bool)>>, AtomicI64);
impl Receiver for OldRefuser {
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
        let mut sessions: Vec<String> = batch
            .records
            .iter()
            .filter_map(|record| record.session_id.clone())
            .collect();
        sessions.dedup();
        let old: Vec<String> = sessions
            .iter()
            .filter(|session| {
                session.starts_with("old-")
                    || ["local-only", REFUSED, "remote-only"].contains(&session.as_str())
            })
            .cloned()
            .collect();
        let at = self.1.load(SeqCst);
        for session in &sessions {
            let taken = !old.contains(session);
            self.0.lock().unwrap().push((at, session.clone(), taken));
        }
        if !old.is_empty() {
            let settled = batch
                .records
                .iter()
                .filter(|record| {
                    record
                        .session_id
                        .as_ref()
                        .is_some_and(|session| !old.contains(session))
                })
                .map(|record| record.revision_id.clone())
                .collect();
            return Err(ReceiverFailure {
                hold: Some(
                    old.iter()
                        .map(|session| HeldSession {
                            source: "claude".into(),
                            session_id: session.clone(),
                            reason: refusal_reason(Some(CODE)),
                        })
                        .collect(),
                ),
                settled,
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

/// Many old batches refused as predating the policy, one session each, then
/// new sessions: the first new session is taken within minutes, and the
/// session-scoped code never has the job refused whole.
#[test]
fn many_old_refused_batches_then_new_sessions_take_the_new_ones_within_minutes() {
    use agent_relay_desktop_core::history::delivery::refused::refusing_all;
    let fixture = fixture_with(DeliveryLimits {
        max_batch_records: 1,
        ..DeliveryLimits::default()
    });
    for session in ["local-only", REFUSED, "remote-only"] {
        fixture.add_session(session);
    }
    for n in 0..20 {
        fixture.add_session(&format!("old-{n:02}"));
    }
    for n in 0..3 {
        fixture.add_session(&format!("new-{n}"));
    }
    let receiver = OldRefuser(Mutex::new(vec![]), AtomicI64::new(0));
    let receivers = SingleReceiver::new("fixture", "one", &receiver);
    let start = system_clock();
    let mut first = None;
    for minute in (0..60 * 72).step_by(10) {
        receiver.1.store(minute, SeqCst);
        let tick = AtomicI64::new(0);
        let clock = move || start + minute * 60_000 + tick.fetch_add(1, SeqCst);
        drain(
            &fixture.path(),
            &receivers,
            &DrainOptions::new("worker"),
            &clock,
            &|| false,
        )
        .unwrap();
        assert_eq!(
            refusing_all(&fixture.conn, &fixture.job_id).unwrap(),
            None,
            "refused whole at minute {minute}"
        );
        if first.is_none()
            && receiver
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|(_, _, taken)| *taken)
        {
            first = Some(minute);
        }
        if first.is_some() && minute > 120 {
            break;
        }
    }
    assert!(
        first.is_some_and(|minute| minute <= 70),
        "first new session taken at {first:?} minutes"
    );
}
