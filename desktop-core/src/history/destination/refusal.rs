//! Records the receiver keeps rejecting with a 400 or 422 are never skipped:
//! the sessions they belong to are refused, so the worker sets those
//! sessions aside and tries them again later, and sends the rest again.
use super::{
    DeliveryAcknowledgment, DeliveryFailure, HeldSession, HistoryExportBatch, ReceiverRejection,
};
use crate::history::delivery::refused::refusal_reason;

/// What a refusal carries: the receiver's code and status (400 or 422) of
/// its last rejection, and the revisions it accepted on the way.
#[derive(Debug, Default)]
pub(super) struct Refused {
    pub(super) code: Option<String>,
    pub(super) status: Option<u16>,
    pub(super) accepted: Vec<String>,
}
impl Refused {
    /// The code and status of a rejection, if it is one.
    pub(super) fn of(error: &anyhow::Error) -> Refused {
        let rejection = error.downcast_ref::<ReceiverRejection>();
        Refused {
            code: rejection.and_then(|rejection| rejection.code.clone()),
            status: rejection.map(|rejection| rejection.status),
            accepted: Vec::new(),
        }
    }

    /// Take a later rejection's code and status, keeping the earlier ones
    /// where it gave none.
    pub(super) fn update(&mut self, error: &anyhow::Error) {
        let later = Refused::of(error);
        self.code = later.code.or(self.code.take());
        self.status = later.status.or(self.status);
    }

    /// This rejection with the revisions accepted on the way.
    pub(super) fn with(&self, accepted: &[String]) -> Refused {
        Refused {
            code: self.code.clone(),
            status: self.status,
            accepted: accepted.to_vec(),
        }
    }
}

/// The revisions the receiver accepted on the way to a refusal: they stand,
/// so the rest of the batch sent again leaves them out.
#[derive(Debug)]
pub(super) struct Accepted(pub(super) Vec<String>);
impl std::fmt::Display for Accepted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} records accepted before the refusal",
            self.0.len()
        )
    }
}

/// Nothing known of the rejection but the revisions accepted with it: what
/// the receiver accepted on the same send stands with the refusal.
impl From<&DeliveryAcknowledgment> for Refused {
    fn from(ack: &DeliveryAcknowledgment) -> Refused {
        Refused {
            accepted: ack.accepted_revision_ids.clone(),
            ..Refused::default()
        }
    }
}

/// The revisions [`refuse`] carried with a refusal as accepted.
pub(super) fn accepted(error: &anyhow::Error) -> Vec<String> {
    error
        .downcast_ref::<Accepted>()
        .map(|accepted| accepted.0.clone())
        .unwrap_or_default()
}

/// Whether every record of `batch` belongs to one session. A rejection of
/// such a batch refuses that session whole, so a refused session costs one
/// request per attempt instead of a search through its records.
pub(super) fn one_session(batch: &HistoryExportBatch) -> bool {
    batch
        .records
        .windows(2)
        .all(|pair| pair[0].source == pair[1].source && pair[0].session_id == pair[1].session_id)
}

/// Fails with the refusal of the sessions of `parent`'s `rejected` records,
/// held with the receiver's code and carrying the records it accepted
/// meanwhile; passes when nothing was rejected. The status is the
/// receiver's, 422 when the refusal was found from progress alone.
pub(super) fn refuse(
    parent: &HistoryExportBatch,
    rejected: &[String],
    refused: &Refused,
) -> anyhow::Result<()> {
    if rejected.is_empty() {
        return Ok(());
    }
    let reason = refusal_reason(refused.code.as_deref());
    let mut hold: Vec<HeldSession> = Vec::new();
    for record in &parent.records {
        let session_id = record.session_id.as_deref().unwrap_or("");
        if rejected.contains(&record.revision_id)
            && !hold
                .iter()
                .any(|held| held.source == record.source && held.session_id == session_id)
        {
            hold.push(HeldSession {
                source: record.source.clone(),
                session_id: session_id.to_string(),
                reason: reason.clone(),
            });
        }
    }
    eprintln!(
        "receiver refused upload sessions count={} records={}",
        hold.len(),
        rejected.len()
    );
    let rejection = ReceiverRejection {
        failure: DeliveryFailure::ReceiverRejected,
        status: refused.status.unwrap_or(422),
        recovery: None,
        retry_after_ms: None,
        hold: Some(hold),
        code: refused.code.clone(),
    };
    Err(anyhow::Error::from(rejection).context(Accepted(refused.accepted.clone())))
}
