//! A request lifetime shared by its route and detached blocking admission work.
//! No credential or identity is carried here. Commit and cancellation use one
//! atomic state: cancellation winning first forbids a later queue commit.
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};
use std::time::Instant;

const OPEN: u8 = 0;
const COMMITTED: u8 = 1;
const CANCELLED: u8 = 2;

struct State {
    deadline: Instant,
    phase: AtomicU8,
}

#[derive(Clone)]
pub(crate) struct QueueGate(Arc<State>);

impl QueueGate {
    pub(crate) fn new(deadline: Instant) -> Self {
        Self(Arc::new(State {
            deadline,
            phase: AtomicU8::new(OPEN),
        }))
    }

    pub(crate) fn deadline(&self) -> Instant {
        self.0.deadline
    }

    pub(crate) fn is_current(&self, now: Instant) -> bool {
        match self.0.phase.load(Ordering::SeqCst) {
            OPEN => now < self.0.deadline,
            COMMITTED => true,
            _ => false,
        }
    }

    pub(crate) fn commit(&self, now: Instant) -> bool {
        now < self.0.deadline
            && self
                .0
                .phase
                .compare_exchange(OPEN, COMMITTED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    pub(crate) fn cancel(&self) {
        self.0.phase.store(CANCELLED, Ordering::SeqCst);
    }

    pub(crate) fn cancel_on_drop(&self) -> CancelOnDrop {
        CancelOnDrop(Some(self.clone()))
    }
}

pub(crate) struct CancelOnDrop(Option<QueueGate>);

impl CancelOnDrop {
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(queue) = &self.0 {
            queue.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn cancelled_or_expired_request_cannot_commit_later() {
        let now = Instant::now();
        for cancel in [false, true] {
            let queue = QueueGate::new(now + Duration::from_secs(1));
            if cancel {
                drop(queue.cancel_on_drop());
            }
            let attempt = if cancel {
                now
            } else {
                now + Duration::from_secs(1)
            };
            assert!(!queue.commit(attempt));
            assert!(!queue.is_current(attempt));
        }
    }

    #[test]
    fn commit_preserves_witness_lifetime_but_not_request_cancellation() {
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(1));
        assert!(queue.commit(now));
        assert!(!queue.commit(now));
        assert!(queue.is_current(now + Duration::from_secs(2)));
        queue.cancel();
        assert!(!queue.is_current(now));
    }

    #[test]
    fn successful_response_disarms_its_lifetime_guard() {
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(1));
        let mut guard = queue.cancel_on_drop();
        assert!(queue.commit(now));
        guard.disarm();
        drop(guard);
        assert!(queue.is_current(now + Duration::from_secs(2)));
    }
}
