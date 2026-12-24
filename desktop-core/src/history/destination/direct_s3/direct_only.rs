//! A receiver with no batch route takes every batch as an object: what
//! [`Memory`] notes when the batch POST answers 404, and how a retry's
//! remainder and its acknowledgment are made from an earlier verdict.

use super::{
    verdict, DeliveryAcknowledgment, DeliveryFailure, HistoryExportBatch, Memory, ReceiverContext,
    ReceiverFailure, ReceiverRejection, Stage,
};
use std::{collections::HashSet, sync::Mutex};

/// The verdict on a failed batch POST. A site that hands out upload
/// credentials but answers the batch route 404 takes objects only: remember
/// it, and leave the batch for a pass that sends it (or what is left of it)
/// as an object, instead of failing it as evidence the receiver never takes.
pub(in super::super) fn posted(
    memory: &Mutex<Memory>,
    direct: bool,
    error: &anyhow::Error,
) -> ReceiverFailure {
    let absent = error
        .downcast_ref::<ReceiverRejection>()
        .is_some_and(|rejection| rejection.status == 404);
    if !(direct && absent) {
        return verdict(error);
    }
    memory
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .note_no_batch_route();
    DeliveryFailure::Transient.into()
}

/// Whether the receiver has shown it has no batch route (see [`Memory`]).
pub(super) fn no_batch_route(stage: &Stage<'_>) -> bool {
    stage
        .published
        .0
        .direct
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .no_batch_route
}

/// The revisions an earlier attempt already decided: accepted, suppressed,
/// rejected, none of them sent again. Revisions on the isolation frontier
/// are still undecided.
pub(super) fn decided<'a>(context: &ReceiverContext<'a>) -> HashSet<&'a str> {
    context
        .accepted_revision_ids
        .iter()
        .chain(context.suppressed_revision_ids)
        .chain(context.rejected_revision_ids)
        .map(String::as_str)
        .collect()
}

/// A queued acknowledgment for the remainder of a batch, merged with what
/// earlier attempts decided, as the batch route merges a retry's receipt:
/// the earlier accepted revisions stay accepted, and once any revision is
/// accepted, the earlier provisional rejections are suppressed.
pub(super) fn merged(
    remainder: DeliveryAcknowledgment,
    batch: &HistoryExportBatch,
    context: &ReceiverContext<'_>,
) -> DeliveryAcknowledgment {
    let mut accepted = context.accepted_revision_ids.to_vec();
    accepted.extend(remainder.accepted_revision_ids);
    let mut suppressed = context.suppressed_revision_ids.to_vec();
    let rejected = if accepted.is_empty() {
        context.rejected_revision_ids.to_vec()
    } else {
        suppressed.extend_from_slice(context.rejected_revision_ids);
        vec![]
    };
    DeliveryAcknowledgment {
        batch_id: batch.batch_id.clone(),
        accepted_revision_ids: accepted,
        unsupported_revision_ids: vec![],
        suppressed_revision_ids: suppressed,
        rejected_revision_ids: rejected,
        isolation_frontier: vec![],
        acceptance_level: remainder.acceptance_level,
    }
}
