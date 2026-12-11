//! What a receiver answers for a delivered batch, and the isolation search
//! it may leave behind.
use super::*;

/// A durable node in a destination's rejected-batch isolation search.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IsolationTask {
    pub revision_ids: Vec<String>,
    /// True when the receiver already rejected this exact subset. Such a node
    /// can be split locally before another request is needed.
    pub rejected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeliveryAcknowledgment {
    pub batch_id: String,
    /// Exact revision_ids, not bare record IDs or a remote high-water mark.
    pub accepted_revision_ids: Vec<String>,
    /// Revisions the receiver cannot handle under the current protocol. These
    /// block the job so a receiver upgrade can accept them later.
    pub unsupported_revision_ids: Vec<String>,
    /// Revisions proven, by transport isolation, to be individually rejected
    /// while sibling revisions are accepted. This is an internal adapter
    /// result and is never populated directly from a receiver receipt.
    #[serde(default)]
    pub suppressed_revision_ids: Vec<String>,
    /// Provisional singleton rejections. Core persists these so an interrupted
    /// isolation resumes, but never advances or counts them as skipped.
    #[serde(default)]
    pub rejected_revision_ids: Vec<String>,
    /// Unfinished isolation search nodes. Core persists the snapshot without
    /// interpreting it as acceptance or suppression.
    #[serde(default)]
    pub isolation_frontier: Vec<IsolationTask>,
    pub acceptance_level: AcceptanceLevel,
    /// Sessions the receiver erased: their records were acknowledged but not
    /// stored. Settling turns their upload off; see `erased`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub erased_sessions: Vec<SessionIdentity>,
}

/// Validate an acknowledgment against every exact revision in this batch.
/// Partial acceptance keeps the entire immutable batch retryable; the receiver
/// must deduplicate accepted revisions. Unsupported records block the job.
/// Only records independently isolated by the adapter may be suppressed.
/// Async receipt-only acceptance must be polled by the adapter until durable;
/// it is intentionally not representable as a successful acknowledgment here.
pub(super) fn isolation_frontier_ids(
    frontier: &[IsolationTask],
    expected: &HashSet<String>,
) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for task in frontier {
        ensure!(!task.revision_ids.is_empty(), "empty isolation task");
        for revision in &task.revision_ids {
            ensure!(
                expected.contains(revision) && ids.insert(revision.clone()),
                "invalid isolation task revision"
            );
        }
    }
    Ok(ids)
}
