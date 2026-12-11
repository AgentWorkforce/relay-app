//! A batch's receipt: what decides that the receiver acknowledged it.
use super::*;

/// The receiver may add receipt fields; only these decide acknowledgment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    protocol_version: u32,
    batch_id: String,
    accepted_revision_ids: Vec<String>,
    unsupported_revision_ids: Vec<String>,
    acceptance_level: String,
    #[serde(default)]
    deleted_sessions: Option<serde_json::Value>,
}
pub(super) fn receipt(
    value: &serde_json::Value,
    batch: &HistoryExportBatch,
) -> Result<DeliveryAcknowledgment> {
    let result = Receipt::deserialize(value).map_err(|_| fail(DeliveryFailure::InvalidPayload))?;
    require(
        result.protocol_version == 1
            && result.batch_id == batch.batch_id
            && result.acceptance_level == "durable",
        DeliveryFailure::InvalidPayload,
    )?;
    let submitted: HashSet<_> = batch
        .records
        .iter()
        .map(|record| record.revision_id.as_str())
        .collect();
    let mut seen = HashSet::new();
    for id in result
        .accepted_revision_ids
        .iter()
        .chain(&result.unsupported_revision_ids)
    {
        require(
            submitted.contains(id.as_str()) && seen.insert(id),
            DeliveryFailure::InvalidPayload,
        )?;
    }
    Ok(DeliveryAcknowledgment {
        erased_sessions: super::erased::erased_sessions(result.deleted_sessions.as_ref(), batch),
        batch_id: result.batch_id,
        accepted_revision_ids: result.accepted_revision_ids,
        unsupported_revision_ids: result.unsupported_revision_ids,
        suppressed_revision_ids: vec![],
        rejected_revision_ids: vec![],
        isolation_frontier: vec![],
        acceptance_level: AcceptanceLevel::Durable,
    })
}
