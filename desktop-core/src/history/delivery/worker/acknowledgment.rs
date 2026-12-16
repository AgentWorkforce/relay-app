use super::*;

/// Every acknowledged, unsupported, adapter-suppressed, provisionally rejected,
/// or pending-isolation id must be a distinct revision of this exact batch.
/// Core rejects a partial acceptance as a retryable hole.
pub(super) fn check_acknowledgment(
    ack: &DeliveryAcknowledgment,
    batch: &HistoryExportBatch,
) -> Result<(), ReceiverFailure> {
    let expected: HashSet<&str> = batch
        .records
        .iter()
        .map(|record| record.revision_id.as_str())
        .collect();
    if ack.batch_id != batch.batch_id {
        return Err(DeliveryFailure::InvalidPayload.into());
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for id in ack
        .accepted_revision_ids
        .iter()
        .chain(ack.unsupported_revision_ids.iter())
        .chain(ack.suppressed_revision_ids.iter())
        .chain(ack.rejected_revision_ids.iter())
    {
        if !expected.contains(id.as_str()) || !seen.insert(id.as_str()) {
            return Err(DeliveryFailure::InvalidPayload.into());
        }
    }
    for task in &ack.isolation_frontier {
        if task.revision_ids.is_empty() {
            return Err(DeliveryFailure::InvalidPayload.into());
        }
        for id in &task.revision_ids {
            if !expected.contains(id.as_str()) || !seen.insert(id.as_str()) {
                return Err(DeliveryFailure::InvalidPayload.into());
            }
        }
    }
    Ok(())
}
