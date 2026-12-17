use super::*;
use crate::history::delivery::refused::{
    is_refusal, recovered_sessions, refuse_sessions, release_due, unsettled_sessions,
    waiting_sessions,
};

impl Worker<'_> {
    /// A History server's 400 or 422 refuses sessions, not the job: the
    /// refused sessions' records are set aside, kept and tried again on
    /// their own schedule, and the rest of the batch goes again at once. Only
    /// a failure that names refused sessions does: an upload inbox's refusal
    /// names none and is recorded as before. A hold that also names sessions
    /// waiting for ownership holds those as such. Returns how the batch
    /// concluded, or `None` when the failure is not a refusal and is recorded
    /// as usual.
    pub(super) fn refuse(
        &self,
        claim: &ClaimedBatch,
        failure: &ReceiverFailure,
    ) -> Result<Option<Concluded>> {
        if failure.failure != DeliveryFailure::ReceiverRejected || failure.recovery.is_some() {
            return Ok(None);
        }
        let Some(held) = failure.hold.as_deref() else {
            return Ok(None);
        };
        let Some(reason) = held.iter().find(|session| is_refusal(&session.reason)) else {
            // An acquisition hold alone is not a refusal.
            return Ok(None);
        };
        let attempted = !failure.deferred;
        let accepted = &failure.settled;
        let refused = match refuse_sessions(
            self.conn,
            &claim.lease,
            held,
            accepted,
            attempted,
            self.clock,
        ) {
            // The hold named no record of the batch: refuse every session of
            // it the receiver has not settled instead, so a refusal never
            // leaves the job blocked.
            Err(ConflictRecoveryError::Rejected(_)) => {
                eprintln!(
                    "session refusal named no record of the batch; refusing its unsettled sessions"
                );
                let unsettled = unsettled_sessions(claim, accepted, &reason.reason);
                refuse_sessions(
                    self.conn,
                    &claim.lease,
                    &unsettled,
                    accepted,
                    attempted,
                    self.clock,
                )
            }
            refused => refused,
        };
        let deferred = match refused {
            Ok(()) => {
                return Ok(Some(Concluded {
                    settled: None,
                    failed: false,
                }))
            }
            Err(ConflictRecoveryError::Rejected(_)) => "nothing of the batch is left unsettled",
            Err(ConflictRecoveryError::Storage(_)) => "local storage unavailable",
            Err(error @ ConflictRecoveryError::Fenced) => {
                eprintln!("session refusal fenced: lease ownership changed");
                return Err(error.into());
            }
        };
        // Retried with the usual backoff, never blocked on the refusal.
        eprintln!("session refusal deferred: {deferred}");
        record_failure(
            self.conn,
            &claim.lease,
            DeliveryFailure::Transient,
            None,
            self.clock,
        )?;
        Ok(Some(Concluded {
            settled: None,
            failed: true,
        }))
    }

    /// Before a batch is sent: the records of sessions that still wait out
    /// a refusal are set aside unsent, as a deferred refusal that does not
    /// count as an attempt, so a refused session is asked about at most once
    /// per wait.
    pub(super) fn set_aside(&self, claim: &ClaimedBatch) -> Result<(), ReceiverFailure> {
        let waiting = waiting_sessions(self.conn, claim)
            .map_err(|_| ReceiverFailure::from(DeliveryFailure::Transient))?;
        if waiting.is_empty() {
            return Ok(());
        }
        Err(ReceiverFailure {
            deferred: true,
            hold: Some(waiting),
            ..DeliveryFailure::ReceiverRejected.into()
        })
    }

    /// A batch the receiver acknowledged whole ends the refusal of every
    /// session it carried. A failure here only delays that until the
    /// session's next scheduled attempt.
    pub(super) fn recovered(&self, claim: &ClaimedBatch) {
        if let Err(error) = recovered_sessions(self.conn, claim) {
            eprintln!("refused session recovery deferred: {error:#}");
        }
    }

    /// Release the next attempt of each refused session whose wait is over.
    pub(super) fn release_refused(&self, job_id: &str) -> Result<()> {
        release_due(self.conn, job_id, (self.clock)())?;
        Ok(())
    }
}
