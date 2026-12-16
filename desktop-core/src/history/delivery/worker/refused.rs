use super::*;
use crate::history::delivery::refused::{
    is_refusal, recovered_sessions, refusal_reason, refuse_sessions, release_due,
    unsettled_sessions, waiting_sessions,
};

impl Worker<'_> {
    /// A receiver's 400 or 422 refuses sessions, not the job: the refused
    /// sessions' records are set aside, kept and tried again on their own
    /// schedule, and the rest of the batch goes again at once. A refusal
    /// that names no session refuses every session of the batch the
    /// receiver has not settled. Returns how the batch concluded, or `None`
    /// when the failure is not a refusal or cannot be applied and is
    /// recorded as usual.
    pub(super) fn refuse(
        &self,
        claim: &ClaimedBatch,
        failure: &ReceiverFailure,
    ) -> Result<Option<Concluded>> {
        if failure.failure != DeliveryFailure::ReceiverRejected || failure.recovery.is_some() {
            return Ok(None);
        }
        let held = match failure.hold.as_deref() {
            Some(held) if held.iter().all(|session| is_refusal(&session.reason)) => held.to_vec(),
            // An acquisition hold is not a refusal.
            Some(_) => return Ok(None),
            None => unsettled_sessions(claim, &refusal_reason(None)),
        };
        if held.is_empty() {
            return Ok(None);
        }
        match refuse_sessions(
            self.conn,
            &claim.lease,
            &held,
            !failure.deferred,
            self.clock,
        ) {
            Ok(()) => Ok(Some(Concluded {
                settled: None,
                failed: false,
            })),
            Err(ConflictRecoveryError::Rejected(_)) => {
                eprintln!("session refusal rejected: no record of the batch was named");
                Ok(None)
            }
            Err(ConflictRecoveryError::Storage(_)) => {
                eprintln!("session refusal deferred: local storage unavailable");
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
            Err(error @ ConflictRecoveryError::Fenced) => {
                eprintln!("session refusal fenced: lease ownership changed");
                Err(error.into())
            }
        }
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
