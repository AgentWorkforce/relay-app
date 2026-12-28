//! A receiver with no batch route takes every batch as an object: what
//! [`Memory`] notes when the batch POST answers 404, for how long, and how a
//! retry's remainder and its acknowledgment are made from an earlier verdict.

use super::{
    batch_segment, child_batch, verdict, DeliveryAcknowledgment, DeliveryFailure,
    DirectUploadSource, HistoryExportBatch, Memory, ReceiverContext, ReceiverFailure,
    ReceiverRejection, Stage,
};
use chrono::Utc;
use std::collections::HashSet;

/// A receiver's base URL (`None` for the default) and the upload source a
/// batch to it goes through.
pub(super) type Scope = (Option<String>, String, String);

/// How long a receiver's 404 for the batch route stands: after this the next
/// send that would have posted asks the batch route again.
const NO_ROUTE_FOR_MS: i64 = 15 * 60_000;

fn scope(stage: &Stage<'_>, source: &DirectUploadSource) -> Scope {
    (
        stage.base_url.map(str::to_owned),
        source.api_url.clone(),
        source.workspace_id.clone(),
    )
}

/// Whether the batch route answered 404.
fn absent(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<ReceiverRejection>()
        .is_some_and(|rejection| rejection.status == 404)
}

/// The verdict on a failed batch POST. A site that hands out upload
/// credentials but answers the batch route 404 takes objects only: remember
/// it for this receiver and source, and leave the batch for a pass that
/// sends it (or what is left of it) as an object, instead of failing it as
/// evidence the receiver never takes.
pub(in super::super) fn posted(
    stage: Stage<'_>,
    source: Option<&DirectUploadSource>,
    error: &anyhow::Error,
) -> ReceiverFailure {
    let Some(source) = source.filter(|_| absent(error)) else {
        return verdict(error);
    };
    let mut memory = stage
        .published
        .0
        .direct
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    note(
        &mut memory,
        scope(&stage, source),
        Utc::now().timestamp_millis(),
    );
    DeliveryFailure::Transient.into()
}

/// Whether an isolation pass that made progress before `error` keeps it: a
/// transient failure, or the batch route's 404 on a site with an upload
/// source, noted as [`posted`] notes it so what is left then goes as an
/// object.
pub(in super::super) fn retryable(
    failure: DeliveryFailure,
    error: &anyhow::Error,
    stage: Stage<'_>,
    source: Option<&DirectUploadSource>,
) -> bool {
    failure == DeliveryFailure::Transient
        || posted(stage, source, error).failure == DeliveryFailure::Transient
}

fn note(memory: &mut Memory, scope: Scope, now_ms: i64) {
    if memory.no_batch_route.insert(scope, now_ms).is_none() {
        eprintln!("receiver has no batch route; sending every batch as an object");
    }
}

fn stands(memory: &mut Memory, scope: &Scope, now_ms: i64) -> bool {
    let learned = memory.no_batch_route.get(scope).copied();
    let stands = learned.is_some_and(|at| now_ms.saturating_sub(at) < NO_ROUTE_FOR_MS);
    if learned.is_some() && !stands {
        memory.no_batch_route.remove(scope);
    }
    stands
}

/// Whether this receiver has shown, recently, that it has no batch route
/// (see [`Memory`]).
pub(super) fn no_batch_route(stage: &Stage<'_>, source: &DirectUploadSource) -> bool {
    let mut memory = stage
        .published
        .0
        .direct
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    stands(
        &mut memory,
        &scope(stage, source),
        Utc::now().timestamp_millis(),
    )
}

/// The verdict on a batch that cannot go as an object to a receiver with no
/// batch route: nothing this receiver takes, so it is set aside rather than
/// posted to a route that is not there.
pub(super) fn unsendable() -> ReceiverFailure {
    eprintln!("batch cannot go as an object and the receiver has no batch route; setting it aside");
    DeliveryFailure::UnsupportedEvidence.into()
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

/// Whether any revision of `batch` is still undecided.
pub(super) fn undecided_left(batch: &HistoryExportBatch, context: &ReceiverContext<'_>) -> bool {
    let decided = decided(context);
    batch
        .records
        .iter()
        .any(|record| !decided.contains(record.revision_id.as_str()))
}

/// Whether the object stored under `key` holds exactly the revisions of
/// `batch` not in `decided`. Its key names the batch it was stored as: the
/// child batch of what was left (a retry's remainder, which may be all of
/// it when only an isolation frontier was saved) or, when nothing was
/// decided, the batch itself. Only the key's own tail counts, as
/// [`super::object_key`] writes it (`o=<origin>/b=<batch>/d=<digest>-w<seq>
/// .json.zst`): the prefix Control served may hold anything.
pub(super) fn holds(key: &str, batch: &HistoryExportBatch, decided: &HashSet<&str>) -> bool {
    let left: Vec<_> = batch
        .records
        .iter()
        .filter(|record| !decided.contains(record.revision_id.as_str()))
        .cloned()
        .collect();
    let mut tail = key.rsplit('/');
    let (leaf, named, origin) = (tail.next(), tail.next(), tail.next());
    if origin != Some(format!("o={}", batch.origin_id).as_str()) || !leaf.is_some_and(object_leaf) {
        return false;
    }
    let names = |id: &str| named == Some(batch_segment(id).as_str());
    names(&child_batch(batch, &left).batch_id) || (decided.is_empty() && names(&batch.batch_id))
}

/// Whether `leaf` is an object's own name: `d=`, 32 hex digits, `-w`, the
/// witness seq, `.json.zst`.
fn object_leaf(leaf: &str) -> bool {
    let Some(rest) = leaf
        .strip_prefix("d=")
        .and_then(|rest| rest.strip_suffix(".json.zst"))
    else {
        return false;
    };
    let Some((digest, seq)) = rest.split_once("-w") else {
        return false;
    };
    digest.len() == 32
        && digest.bytes().all(|b| b.is_ascii_hexdigit())
        && !seq.is_empty()
        && seq.bytes().all(|b| b.is_ascii_digit())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(base: &str, workspace: &str) -> Scope {
        (
            Some(base.into()),
            "https://control".into(),
            workspace.into(),
        )
    }

    /// The note is the receiver's and source's own, and lapses: another
    /// receiver or workspace still posts, and so does this one once
    /// [`NO_ROUTE_FOR_MS`] has passed, so a route that came back is used.
    #[test]
    fn a_missing_batch_route_is_noted_per_receiver_and_lapses() {
        let mut memory = Memory::default();
        let here = scope("https://a", "ws-1");
        note(&mut memory, here.clone(), 1_000);
        assert!(stands(&mut memory, &here, 1_000 + NO_ROUTE_FOR_MS - 1));
        assert!(!stands(&mut memory, &scope("https://b", "ws-1"), 1_000));
        assert!(!stands(&mut memory, &scope("https://a", "ws-2"), 1_000));
        assert!(!stands(&mut memory, &here, 1_000 + NO_ROUTE_FOR_MS));
        assert!(memory.no_batch_route.is_empty(), "a lapsed note is dropped");
        note(&mut memory, here.clone(), 5_000);
        memory.forget_grants();
        assert!(
            !stands(&mut memory, &here, 5_000),
            "a new session asks again"
        );
    }
}
