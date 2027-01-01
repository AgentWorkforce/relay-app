//! One decision supplies both authority and its private, static refusal reason.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurrentFailure {
    ScopeChanged,
    ConnectionClosed,
    EpochChanged,
    Cancelled,
    QueueUnavailable,
    AdmissionExpired,
    CompletionExpired,
}

impl CurrentFailure {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ScopeChanged => "taken_scope_changed",
            Self::ConnectionClosed => "connection_closed",
            Self::EpochChanged => "epoch_changed",
            Self::Cancelled => "cancelled",
            Self::QueueUnavailable => "queue_unavailable",
            Self::AdmissionExpired => "admission_expired",
            Self::CompletionExpired => "completion_expired",
        }
    }
}

impl Reservation {
    fn check_live(&self, now: Instant) -> Result<(), CurrentFailure> {
        if !self.connection.is_open() {
            return Err(CurrentFailure::ConnectionClosed);
        }
        if self.epoch.load(Ordering::SeqCst) != self.generation.load(Ordering::SeqCst) {
            return Err(CurrentFailure::EpochChanged);
        }
        if self.is_cancelled() {
            return Err(CurrentFailure::Cancelled);
        }
        if self
            .queue
            .as_ref()
            .is_some_and(|queue| !queue.is_current(now))
        {
            return Err(CurrentFailure::QueueUnavailable);
        }
        Ok(())
    }

    pub(super) fn live(&self, now: Instant) -> bool {
        self.check_live(now).is_ok()
    }

    fn check_current(&self, now: Instant, completion: bool) -> Result<(), CurrentFailure> {
        self.check_live(now)?;
        let (deadline, reason) = if completion {
            (self.completion_deadline, CurrentFailure::CompletionExpired)
        } else {
            (self.deadline, CurrentFailure::AdmissionExpired)
        };
        if now >= deadline {
            return Err(reason);
        }
        Ok(())
    }

    pub fn is_current(&self, now: Instant) -> bool {
        self.check_current(now, false).is_ok()
    }

    pub fn completion_is_current(&self, now: Instant) -> bool {
        self.check_current(now, true).is_ok()
    }
}

impl Taken {
    /// The passed clock instant and predicate order are shared with the bool API.
    pub(crate) fn check_current(
        &self,
        scope: &Scope,
        now: Instant,
        completion: bool,
    ) -> Result<(), CurrentFailure> {
        if self.call.scope != *scope {
            return Err(CurrentFailure::ScopeChanged);
        }
        self.reservation.check_current(now, completion)
    }

    pub fn is_current(&self, scope: &Scope, now: Instant) -> bool {
        self.check_current(scope, now, false).is_ok()
    }

    /// Completion keeps cancellation, teardown and scope fences after admission TTL.
    /// Production consumes the same typed decision; fixtures retain the bool API.
    #[cfg(test)]
    pub fn completion_is_current(&self, scope: &Scope, now: Instant) -> bool {
        self.check_current(scope, now, true).is_ok()
    }
}

#[cfg(test)]
mod tests;
