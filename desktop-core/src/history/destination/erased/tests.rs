use super::*;
use crate::history::delivery::HistoryExportRecord;
use serde_json::json;
use super::super::isolation::Isolation;
use super::super::{fail, AcceptanceLevel, DeliveryAcknowledgment, DeliveryFailure, IsolationTask};

fn record(n: usize, source: &str, session_id: Option<&str>) -> HistoryExportRecord {
    serde_json::from_value(json!({
        "schema_version": 1, "origin_id": "origin", "record_id": format!("record-{n}"),
        "revision_id": format!("revision-{n}"), "revision": 1, "kind": "session_event",
        "source": source, "session_id": session_id, "operation": "upsert", "payload": {}
    }))
    .unwrap()
}

fn batch() -> HistoryExportBatch {
    serde_json::from_value(json!({
        "schema_version": 1, "origin_id": "origin", "batch_id": "batch", "job_id": "job",
        "generation": 1, "destination_id": "relayhistory", "instance_id": "probe",
        "account_id": "relayhistory:account", "mapping_version": "relayhistory-delivery-v1",
        "records": [
            record(0, "claude", Some("gone")),
            record(1, "codex", Some("kept")),
            record(2, "claude", None),
        ],
    }))
    .unwrap()
}

fn id(source: &str, session_id: &str) -> SessionIdentity {
    SessionIdentity {
        source: source.into(),
        session_id: session_id.into(),
    }
}

#[test]
fn a_receipt_without_the_field_names_none() {
    assert!(erased_sessions(None, &batch()).is_empty());
    assert!(erased_sessions(Some(&json!(null)), &batch()).is_empty());
    assert!(erased_sessions(Some(&json!({"source": "claude"})), &batch()).is_empty());
}

#[test]
/// Review finding: serde reads `["claude","gone"]` as an entry too. Only
/// objects count, so an array-shaped entry never turns a session off.
#[test]
fn an_array_shaped_entry_never_counts() {
    let value = json!([["claude", "gone"], ["codex", "kept"]]);
    assert!(erased_sessions(Some(&value), &batch()).is_empty());
}

#[test]
fn only_well_formed_entries_the_batch_carried_count_once_each() {
    let value = json!([
        {"source": "claude", "sessionId": "gone"},
        {"source": "claude", "sessionId": "gone"},
        {"source": "codex", "sessionId": "gone"},
        {"source": "claude", "sessionId": "elsewhere"},
        {"source": "claude", "session_id": "kept"},
        {"source": 7, "sessionId": "kept"},
        "claude:kept",
        ["claude", "gone"],
        ["codex", "kept"],
        {"source": "codex", "sessionId": "kept", "extra": true},
    ]);
    assert_eq!(
        erased_sessions(Some(&value), &batch()),
        [id("claude", "gone"), id("codex", "kept")]
    );
}

/// Accept every record of each child; name `claude:gone` erased in the
/// receipt of a child that carries it, and refuse after `limit` children
/// with a rate limit.
fn stub(limit: usize) -> impl Fn(&HistoryExportBatch) -> anyhow::Result<DeliveryAcknowledgment> {
    let sent = std::cell::Cell::new(0);
    move |child: &HistoryExportBatch| {
        sent.set(sent.get() + 1);
        if sent.get() > limit {
            return Err(fail(DeliveryFailure::RateLimited));
        }
        let carries = child.records.iter().any(|r| r.session_id.as_deref() == Some("gone"));
        Ok(DeliveryAcknowledgment {
            batch_id: child.batch_id.clone(),
            accepted_revision_ids: child.records.iter().map(|r| r.revision_id.clone()).collect(),
            unsupported_revision_ids: vec![],
            suppressed_revision_ids: vec![],
            rejected_revision_ids: vec![],
            isolation_frontier: vec![],
            acceptance_level: AcceptanceLevel::Durable,
            erased_sessions: if carries { vec![id("claude", "gone")] } else { vec![] },
        })
    }
}

/// One isolation task per record, drained first to last.
fn isolation() -> Isolation {
    Isolation {
        requests: 0,
        accepted: vec![],
        rejected: vec![],
        frontier: (0..3)
            .rev()
            .map(|n| IsolationTask { revision_ids: vec![format!("revision-{n}")], rejected: false })
            .collect(),
        erased: vec![],
    }
}

/// Review finding: isolation kept posting children after a receipt named a
/// session erased, and a later rate limit dropped the erasure with the
/// partial acknowledgment. The drain now stops at the first erasure, so no
/// further child is sent and nothing after it can discard what it learnt.
#[test]
fn isolation_stops_at_the_first_erasure_and_keeps_it() {
    let mut isolation = isolation();
    isolation.drain(&batch(), &stub(1)).unwrap();
    assert_eq!(isolation.requests, 1, "no child is posted after the erasure");
    assert_eq!(isolation.accepted, ["revision-0"]);
    assert_eq!(isolation.erased, [id("claude", "gone")]);
    assert_eq!(isolation.frontier.len(), 2, "the rest waits for the narrowed retry");
}

/// Without an erasure the drain goes on as before.
#[test]
fn isolation_without_an_erasure_drains_every_child() {
    let mut parent = batch();
    parent.records[0].session_id = Some("live".into());
    let mut isolation = isolation();
    isolation.drain(&parent, &stub(3)).unwrap();
    assert_eq!(isolation.requests, 3);
    assert!(isolation.frontier.is_empty() && isolation.erased.is_empty());
}
