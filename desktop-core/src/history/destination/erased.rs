//! A receipt's `deletedSessions`: the sessions Agent Relay erased, whose
//! records it acknowledged without storing them. Settling the acknowledgment
//! turns their upload off (`delivery::erased`).
use crate::history::delivery::{HistoryExportBatch, SessionIdentity};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    source: String,
    session_id: String,
}

/// The well-formed entries naming a session `batch` carried, once each, in
/// receipt order. Each entry must be an object `{source, sessionId}`; serde
/// would also read a `[source, sessionId]` array as one, and the receiver
/// never sends that. The field is optional and advisory: a receiver without
/// it, or an entry that is malformed or names a session the batch did not
/// carry, is ignored and never fails the acknowledgment.
pub(super) fn erased_sessions(
    value: Option<&serde_json::Value>,
    batch: &HistoryExportBatch,
) -> Vec<SessionIdentity> {
    let Some(entries) = value.and_then(serde_json::Value::as_array) else {
        return vec![];
    };
    let carried: HashSet<(&str, &str)> = batch
        .records
        .iter()
        .filter_map(|record| Some((record.source.as_str(), record.session_id.as_deref()?)))
        .collect();
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter(|entry| entry.is_object())
        .filter_map(|entry| Entry::deserialize(entry).ok())
        .filter(|entry| carried.contains(&(entry.source.as_str(), entry.session_id.as_str())))
        .map(|entry| SessionIdentity {
            source: entry.source,
            session_id: entry.session_id,
        })
        .filter(|identity| seen.insert(identity.clone()))
        .collect()
}

#[cfg(test)]
#[path = "erased/tests.rs"]
mod tests;
