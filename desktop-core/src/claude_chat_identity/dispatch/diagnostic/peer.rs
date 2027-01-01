//! Bounded, owner-local peer verification diagnostics. Never accepts text to log.
use super::super::super::peer;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Method {
    Initialize,
    Initialized,
    Send,
    Status,
    Cancel,
    Close,
    Other,
}
impl Method {
    pub(in super::super) fn of(value: &Value) -> Self {
        if value["closed"] == true {
            return Self::Close;
        }
        match value["request"]["method"].as_str() {
            Some("initialize") => Self::Initialize,
            Some("notifications/initialized") => Self::Initialized,
            Some("notifications/cancelled") => Self::Cancel,
            Some("tools/call") => match value["request"]["params"]["name"].as_str() {
                Some(super::super::TOOL) => Self::Send,
                Some(super::super::STATUS_TOOL) => Self::Status,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::Initialized => "initialized",
            Self::Send => "send",
            Self::Status => "status",
            Self::Cancel => "cancel",
            Self::Close => "close",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Outcome {
    PermitTimeout,
    PermitUnavailable,
    WorkerSchedulingTimeout,
    WorkerLateStart,
    ExpectedTimeout,
    ExpectedUnavailable,
    VerificationTimeout,
    ResultTimeout,
    PlatformUnavailable,
    HelperUnavailable,
    RuntimeUnverified,
    PeerChanged,
    WorkerFailed,
    Verified,
    Cancelled,
}
impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Self::PermitTimeout => "permit_timeout",
            Self::PermitUnavailable => "permit_unavailable",
            Self::WorkerSchedulingTimeout => "worker_scheduling_timeout",
            Self::WorkerLateStart => "worker_late_start",
            Self::ExpectedTimeout => "expected_timeout",
            Self::ExpectedUnavailable => "expected_unavailable",
            Self::VerificationTimeout => "verification_timeout",
            Self::ResultTimeout => "result_timeout",
            Self::PlatformUnavailable => "platform_unavailable",
            Self::HelperUnavailable => "helper_unavailable",
            Self::RuntimeUnverified => "runtime_unverified",
            Self::PeerChanged => "peer_changed",
            Self::WorkerFailed => "worker_failed",
            Self::Verified => "verified",
            Self::Cancelled => "cancelled",
        }
    }
}
impl From<peer::Refusal> for Outcome {
    fn from(value: peer::Refusal) -> Self {
        match value {
            peer::Refusal::PlatformUnavailable => Self::PlatformUnavailable,
            peer::Refusal::PeerUnavailable => Self::HelperUnavailable,
            peer::Refusal::RuntimeUnverified => Self::RuntimeUnverified,
            peer::Refusal::PeerChanged => Self::PeerChanged,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    Permit,
    Queued,
    Expected,
    Verification,
    Complete,
}
impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Permit => "permit",
            Self::Queued => "queued",
            Self::Expected => "expected",
            Self::Verification => "verification",
            Self::Complete => "complete",
        }
    }
    fn timeout(self) -> Outcome {
        match self {
            Self::Permit => Outcome::PermitTimeout,
            Self::Queued => Outcome::WorkerSchedulingTimeout,
            Self::Expected => Outcome::ExpectedTimeout,
            Self::Verification => Outcome::VerificationTimeout,
            Self::Complete => Outcome::ResultTimeout,
        }
    }
}

#[derive(Clone)]
pub(in super::super) struct Progress(Arc<AtomicU8>);
impl Progress {
    fn new() -> Self {
        Self(Arc::new(AtomicU8::new(Phase::Permit as u8)))
    }
    fn enter(&self, phase: Phase) {
        self.0.store(phase as u8, Ordering::Release);
    }
    pub(in super::super) fn verifying(&self) {
        self.enter(Phase::Verification);
    }
    fn phase(&self) -> Phase {
        match self.0.load(Ordering::Acquire) {
            0 => Phase::Permit,
            1 => Phase::Queued,
            2 => Phase::Expected,
            3 => Phase::Verification,
            _ => Phase::Complete,
        }
    }
}

#[derive(Clone, Copy)]
struct Stamp {
    core: u32,
    helper: i32,
    method: Method,
    attempt: u64,
    started: Instant,
}
impl Stamp {
    fn line(self, outcome: Outcome, phase: Phase, now: Instant) -> String {
        format!("[claude-native-peer] core_pid={} helper_pid={} method={} attempt={} outcome={} phase={} elapsed_ms={}",
            self.core, self.helper, self.method.name(), self.attempt, outcome.name(), phase.name(), now.saturating_duration_since(self.started).as_millis())
    }
    fn log(self, outcome: Outcome, phase: Phase) {
        agent_relay_node::relay::diagnostics::write(format_args!(
            "{}",
            self.line(outcome, phase, Instant::now())
        ));
    }
}

struct Attempt {
    stamp: Stamp,
    progress: Progress,
    finished: bool,
}
impl Attempt {
    fn new(helper: i32, method: Method) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            stamp: Stamp {
                core: std::process::id(),
                helper,
                method,
                attempt: NEXT.fetch_add(1, Ordering::Relaxed),
                started: Instant::now(),
            },
            progress: Progress::new(),
            finished: false,
        }
    }
    fn finish(&mut self, outcome: Outcome) {
        self.finished = true;
        self.stamp.log(outcome, self.progress.phase());
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        if !self.finished {
            self.stamp.log(Outcome::Cancelled, self.progress.phase());
        }
    }
}

/// Same bounded semaphore and blocking worker as the native peer gate, with
/// phase-specific outcomes. Late workers never perform verification.
pub(in super::super) async fn verify<T: Send + 'static>(
    pool: Arc<Semaphore>,
    deadline: Instant,
    helper: i32,
    method: Method,
    work: impl FnOnce(&Progress) -> Result<T, Outcome> + Send + 'static,
) -> Option<T> {
    let mut attempt = Attempt::new(helper, method);
    let permit = match tokio::time::timeout_at(deadline.into(), pool.acquire_owned()).await {
        Ok(Ok(permit)) => permit,
        Ok(Err(_)) => {
            attempt.finish(Outcome::PermitUnavailable);
            return None;
        }
        Err(_) => {
            attempt.finish(Outcome::PermitTimeout);
            return None;
        }
    };
    attempt.progress.enter(Phase::Queued);
    let progress = attempt.progress.clone();
    let stamp = attempt.stamp;
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if Instant::now() >= deadline {
            stamp.log(Outcome::WorkerLateStart, progress.phase());
            return Err(Outcome::WorkerLateStart);
        }
        progress.enter(Phase::Expected);
        let result = work(&progress);
        progress.enter(Phase::Complete);
        result
    });
    match tokio::time::timeout_at(deadline.into(), task).await {
        Ok(Ok(Ok(value))) => {
            attempt.finish(Outcome::Verified);
            Some(value)
        }
        Ok(Ok(Err(outcome))) => {
            attempt.finish(outcome);
            None
        }
        Ok(Err(_)) => {
            attempt.finish(Outcome::WorkerFailed);
            None
        }
        Err(_) => {
            attempt.finish(attempt.progress.phase().timeout());
            None
        }
    }
}

#[cfg(test)]
#[path = "peer_tests.rs"]
mod tests;
