//! Records the receiver keeps rejecting with a 400 or 422 are never skipped:
//! the sessions they belong to are refused, so the worker sets those
//! sessions aside and tries them again later, and sends the rest again.
use super::{DeliveryFailure, HeldSession, HistoryExportBatch, ReceiverRejection};
use crate::history::delivery::refused::refusal_reason;

/// The receiver's code of a rejection, if it gave one.
pub(super) fn rejection_code(error: &anyhow::Error) -> Option<String> {
    error
        .downcast_ref::<ReceiverRejection>()
        .and_then(|rejection| rejection.code.clone())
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
/// held with the receiver's `code`; passes when nothing was rejected.
pub(super) fn refuse(
    parent: &HistoryExportBatch,
    rejected: &[String],
    code: Option<&str>,
) -> anyhow::Result<()> {
    if rejected.is_empty() {
        return Ok(());
    }
    let reason = refusal_reason(code);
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
    Err(ReceiverRejection {
        failure: DeliveryFailure::ReceiverRejected,
        status: 422,
        recovery: None,
        retry_after_ms: None,
        hold: Some(hold),
        code: code.map(str::to_owned),
    }
    .into())
}
