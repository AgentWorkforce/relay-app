use super::*;
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn native_method_classes_never_keep_caller_text() {
    for (method, tool, expected) in [
        ("initialize", "private-token", Method::Initialize),
        (
            "notifications/initialized",
            "private-token",
            Method::Initialized,
        ),
        ("notifications/cancelled", "private-token", Method::Cancel),
        ("tools/call", super::super::super::TOOL, Method::Send),
        (
            "tools/call",
            super::super::super::STATUS_TOOL,
            Method::Status,
        ),
        ("tools/call", "private-token", Method::Other),
        ("private-method", "private-token", Method::Other),
    ] {
        let envelope = json!({
            "binding":{"site":"https://private.example", "token":"private-token"},
            "request":{"id":"private-id", "method":method,
                "params":{"name":tool,"arguments":{"text":"private-content"}}}
        });
        assert_eq!(Method::of(&envelope), expected);
        assert!(!Method::of(&envelope).name().contains("private"));
    }
    assert_eq!(Method::of(&json!({"closed":true})), Method::Close);
}

#[test]
fn owner_local_peer_line_contains_only_bounded_static_classes_and_numbers() {
    let started = Instant::now();
    let stamp = Stamp {
        core: 42,
        helper: 7,
        method: Method::Other,
        attempt: 9,
        started,
    };
    assert_eq!(stamp.line(Outcome::RuntimeUnverified, Phase::Verification, started + Duration::from_millis(11)),
        "[claude-native-peer] core_pid=42 helper_pid=7 method=other attempt=9 outcome=runtime_unverified phase=verification elapsed_ms=11");
    for outcome in [
        Outcome::ExpectedUnavailable,
        Outcome::WorkerFailed,
        Outcome::Verified,
        Outcome::Cancelled,
    ] {
        let text = stamp.line(outcome, Phase::Complete, started);
        assert!(text.len() < 220);
        for forbidden in [
            "request",
            "scope",
            "auth",
            "token",
            "http",
            "workspace",
            "private-",
        ] {
            assert!(!text.contains(forbidden), "{forbidden}");
        }
    }
}

#[test]
fn each_peer_refusal_remains_distinguishable() {
    assert_eq!(
        Outcome::from(peer::Refusal::PlatformUnavailable),
        Outcome::PlatformUnavailable
    );
    assert_eq!(
        Outcome::from(peer::Refusal::PeerUnavailable),
        Outcome::HelperUnavailable
    );
    assert_eq!(
        Outcome::from(peer::Refusal::RuntimeUnverified),
        Outcome::RuntimeUnverified
    );
    assert_eq!(
        Outcome::from(peer::Refusal::PeerChanged),
        Outcome::PeerChanged
    );
}

#[test]
fn phase_snapshots_distinguish_queue_and_verification_timeouts() {
    let progress = Progress::new();
    for (phase, outcome) in [
        (Phase::Permit, Outcome::PermitTimeout),
        (Phase::Queued, Outcome::WorkerSchedulingTimeout),
        (Phase::Expected, Outcome::ExpectedTimeout),
        (Phase::Verification, Outcome::VerificationTimeout),
        (Phase::Complete, Outcome::ResultTimeout),
    ] {
        progress.enter(phase);
        assert_eq!(progress.phase().timeout(), outcome);
    }
}

#[tokio::test]
async fn peer_permit_timeout_never_starts_verification() {
    let pool = Arc::new(Semaphore::new(1));
    let _held = pool.clone().acquire_owned().await.unwrap();
    let ran = Arc::new(AtomicBool::new(false));
    let worker = ran.clone();
    let answer = verify(
        pool,
        Instant::now() + Duration::from_millis(20),
        7,
        Method::Send,
        move |_| {
            worker.store(true, Ordering::Release);
            Ok(42)
        },
    )
    .await;
    assert_eq!(answer, None);
    assert!(!ran.load(Ordering::Acquire));
}

#[tokio::test]
async fn closed_peer_pool_never_starts_verification() {
    let pool = Arc::new(Semaphore::new(1));
    pool.close();
    let answer = verify(
        pool,
        Instant::now() + Duration::from_secs(1),
        7,
        Method::Send,
        |_| -> Result<(), Outcome> { panic!("closed pool cannot run peer verification") },
    )
    .await;
    assert!(answer.is_none());
}

#[test]
fn a_worker_started_after_its_deadline_does_not_verify() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (started, entered) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        let blocker = tokio::task::spawn_blocking(move || {
            started.send(()).unwrap();
            held.recv().unwrap();
        });
        entered.recv_timeout(Duration::from_secs(1)).unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let worker = ran.clone();
        let answer = verify(
            Arc::new(Semaphore::new(1)),
            Instant::now() + Duration::from_millis(20),
            7,
            Method::Send,
            move |_| {
                worker.store(true, Ordering::Release);
                Ok(42)
            },
        )
        .await;
        assert_eq!(answer, None);
        release.send(()).unwrap();
        blocker.await.unwrap();
        // This marker waits behind the already queued, expired peer worker.
        tokio::task::spawn_blocking(|| ()).await.unwrap();
        assert!(!ran.load(Ordering::Acquire));
    });
}

#[tokio::test]
async fn classified_verification_preserves_success_and_expected_refusal() {
    let pool = Arc::new(Semaphore::new(1));
    let accepted = verify(
        pool.clone(),
        Instant::now() + Duration::from_secs(1),
        7,
        Method::Send,
        |progress| {
            progress.verifying();
            Ok(42)
        },
    )
    .await;
    assert_eq!(accepted, Some(42));
    let refused = verify(
        pool,
        Instant::now() + Duration::from_secs(1),
        7,
        Method::Send,
        |_| -> Result<(), Outcome> { Err(Outcome::ExpectedUnavailable) },
    )
    .await;
    assert!(refused.is_none());
}

#[tokio::test]
async fn cancelling_a_permit_wait_never_starts_verification() {
    let pool = Arc::new(Semaphore::new(1));
    let held = pool.clone().acquire_owned().await.unwrap();
    let task = tokio::spawn(verify(
        pool.clone(),
        Instant::now() + Duration::from_secs(1),
        7,
        Method::Send,
        |_| -> Result<(), Outcome> { panic!("a cancelled permit waiter cannot run") },
    ));
    tokio::task::yield_now().await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    drop(held);
    assert_eq!(pool.available_permits(), 1);
}
