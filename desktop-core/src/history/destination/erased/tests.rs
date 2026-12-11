use super::*;
use crate::history::delivery::HistoryExportRecord;
use serde_json::json;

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
fn only_well_formed_entries_the_batch_carried_count_once_each() {
    let value = json!([
        {"source": "claude", "sessionId": "gone"},
        {"source": "claude", "sessionId": "gone"},
        {"source": "codex", "sessionId": "gone"},
        {"source": "claude", "sessionId": "elsewhere"},
        {"source": "claude", "session_id": "kept"},
        {"source": 7, "sessionId": "kept"},
        "claude:kept",
        {"source": "codex", "sessionId": "kept", "extra": true},
    ]);
    assert_eq!(
        erased_sessions(Some(&value), &batch()),
        [id("claude", "gone"), id("codex", "kept")]
    );
}
