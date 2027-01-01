//! One response deadline; owned blocking work retains capacity after a waiter leaves.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::time::Instant;
const RESPONSE: Duration = Duration::from_secs(27);
#[derive(Clone)]
pub(super) struct Budget {
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
}
pub(super) fn expired() -> RpcError {
    RpcError::new(
        ErrorKind::CloudFailed,
        "Cloud did not return the uploaded transcript in time. Try again shortly.",
    )
}
impl Budget {
    pub(super) fn new() -> Self {
        Self {
            deadline: Instant::now() + RESPONSE,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
    pub(super) fn remaining(&self) -> Result<Duration, RpcError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || self.cancelled.load(Ordering::SeqCst) {
            Err(expired())
        } else {
            Ok(left)
        }
    }
    pub(super) fn check(&self) -> Result<(), RpcError> {
        self.remaining().map(|_| ())
    }
}
struct Waiting(Budget);
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
    }
}
pub(super) async fn run<T, F>(lane: Arc<tokio::sync::Semaphore>, work: F) -> Result<T, RpcError>
where
    T: Send + 'static,
    F: FnOnce(Budget) -> Result<T, RpcError> + Send + 'static,
{
    let budget = Budget::new();
    let _waiting = Waiting(budget.clone());
    let permit = tokio::time::timeout_at(budget.deadline, lane.acquire_owned())
        .await
        .map_err(|_| expired())?
        .map_err(|_| expired())?;
    let (send, receive) = tokio::sync::oneshot::channel();
    let running = budget.clone();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        // No queued worker may start auth or HTTP after its caller left.
        let result = running.check().and_then(|_| work(running.clone()));
        if running.check().is_ok() {
            let _ = send.send(result);
        }
    });
    receive_before_deadline(receive, &budget).await
}
async fn receive_before_deadline<T>(
    receive: tokio::sync::oneshot::Receiver<Result<T, RpcError>>,
    budget: &Budget,
) -> Result<T, RpcError> {
    let result = tokio::time::timeout_at(budget.deadline, receive)
        .await
        .map_err(|_| expired())?
        .map_err(|_| expired())?;
    // timeout_at may poll an already-ready answer before its expired timer.
    budget.check()?;
    result
}

#[cfg(test)]
mod tests;
