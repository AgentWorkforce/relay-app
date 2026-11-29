//! What `get_relay_message_status` says about one of the person's messages,
//! in the panel's words. Its answer is `{message_id, you, confirmation,
//! deliveries: [{status, state, read_at, replied_at, ...}], note}`, `state`
//! being one of `queued`, `delivered`, `consumed`, `replied`, `failed`:
//! replied for an explicitly correlated reply; read once a delivery has a
//! `read_at` (a protocol marker, not proof a person read it); delivered for
//! a delivered, acked, accepted or consumed delivery; failed for a
//! dead-lettered or failed one; accepted otherwise, including
//! `confirmation: unavailable`. A send's own `delivery`
//! (`queued_unconfirmed`, `queued_offline`) confirms only that it was queued.

use crate::contract::skip_panel::SkipStatus;
use serde_json::Value;

/// Keys whose arrays hold receipts.
const RECEIPTS: [&str; 2] = ["deliveries", "receipts"];

pub fn status_of(answer: &Value) -> SkipStatus {
    if replied(answer) {
        return SkipStatus::Replied;
    }
    if has_read_time(answer) {
        return SkipStatus::Read;
    }
    let states = receipt_states(answer);
    if states
        .iter()
        .any(|s| matches!(s.as_str(), "delivered" | "acked" | "accepted" | "consumed"))
    {
        return SkipStatus::Delivered;
    }
    if states
        .iter()
        .any(|s| matches!(s.as_str(), "dead_lettered" | "failed"))
        || dead_lettered(answer)
    {
        return SkipStatus::Failed;
    }
    SkipStatus::Accepted
}

/// The further of two statuses for one message; a later lookup never takes
/// a message back (a failed receipt after a delivered one keeps delivered).
pub fn later(kept: SkipStatus, found: SkipStatus) -> SkipStatus {
    fn rank(status: SkipStatus) -> u8 {
        match status {
            SkipStatus::Accepted => 0,
            SkipStatus::Failed => 1,
            SkipStatus::Delivered => 2,
            SkipStatus::Read => 3,
            SkipStatus::Replied => 4,
        }
    }
    if rank(found) > rank(kept) {
        found
    } else {
        kept
    }
}

fn dead_lettered(answer: &Value) -> bool {
    RECEIPTS.iter().any(|key| {
        answer[*key].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item["dead_lettered_at"].as_str().is_some_and(|at| !at.is_empty()))
        })
    })
}

fn word(value: &Value) -> Option<String> {
    value.as_str().map(|s| s.trim().to_ascii_lowercase())
}

fn replied(answer: &Value) -> bool {
    if answer["replied"].as_bool() == Some(true) || !answer["replied_at"].is_null() {
        return true;
    }
    let delivered_reply = RECEIPTS.iter().any(|key| {
        answer[*key].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                word(&item["state"]).as_deref() == Some("replied")
                    || item["replied_at"].as_str().is_some_and(|at| !at.is_empty())
            })
        })
    });
    if delivered_reply {
        return true;
    }
    let wake = &answer["recipient_wake"];
    [word(wake), word(&wake["state"]), word(&wake["status"])]
        .into_iter()
        .flatten()
        .any(|state| state == "replied")
}

/// Any `read_at` with a value, anywhere in the answer.
fn has_read_time(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(key, value)| {
            (key == "read_at" && !value.is_null() && value != "") || has_read_time(value)
        }),
        Value::Array(items) => items.iter().any(has_read_time),
        _ => false,
    }
}

fn receipt_states(answer: &Value) -> Vec<String> {
    let mut states = Vec::new();
    for key in RECEIPTS {
        let Some(items) = answer[key].as_array() else {
            continue;
        };
        for item in items {
            for field in ["status", "state"] {
                if let Some(state) = word(&item[field]) {
                    states.push(state);
                }
            }
        }
    }
    states
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn receipts_map_to_the_panel_words() {
        assert_eq!(status_of(&json!({"status": "queued_unconfirmed"})), SkipStatus::Accepted);
        assert_eq!(
            status_of(&json!({"receipts": [{"status": "consumed"}]})),
            SkipStatus::Delivered
        );
        assert_eq!(
            status_of(&json!({"receipts": [{"state": "acked"}]})),
            SkipStatus::Delivered
        );
        assert_eq!(
            status_of(&json!({"receipts": [{"status": "dead_lettered"}]})),
            SkipStatus::Failed
        );
        assert_eq!(
            status_of(&json!({"receipts": [{"status": "failed"}, {"status": "delivered"}]})),
            SkipStatus::Delivered
        );
        assert_eq!(
            status_of(&json!({"receipts": [{"status": "delivered", "read_at": "2026-11-29T03:00:00Z"}]})),
            SkipStatus::Read
        );
        assert_eq!(
            status_of(&json!({"read_markers": [{"read_at": null}], "receipts": []})),
            SkipStatus::Accepted
        );
        assert_eq!(
            status_of(&json!({"recipient_wake": {"state": "replied"}})),
            SkipStatus::Replied
        );
        assert_eq!(status_of(&json!({"recipient_wake": "failed"})), SkipStatus::Accepted);
    }

    #[test]
    fn clouds_delivery_records_map_as_documented() {
        let delivery = |fields: serde_json::Value| {
            let mut base = json!({"id": "d1", "agent_id": "a", "agent_name": "skip",
                "status": "queued", "state": "queued", "created_at": "t", "delivered_at": null,
                "accepted_at": null, "acked_at": null, "replied_at": null,
                "reply_message_id": null, "dead_lettered_at": null, "error": null, "read_at": null});
            for (key, value) in fields.as_object().unwrap() {
                base[key] = value.clone();
            }
            json!({"message_id": "1", "you": "khaliq", "confirmation": "available",
                   "deliveries": [base], "note": ""})
        };
        assert_eq!(status_of(&delivery(json!({}))), SkipStatus::Accepted);
        assert_eq!(status_of(&delivery(json!({"state": "delivered"}))), SkipStatus::Delivered);
        assert_eq!(status_of(&delivery(json!({"state": "consumed"}))), SkipStatus::Delivered);
        assert_eq!(status_of(&delivery(json!({"state": "failed"}))), SkipStatus::Failed);
        assert_eq!(
            status_of(&delivery(json!({"status": "queued", "dead_lettered_at": "t"}))),
            SkipStatus::Failed
        );
        assert_eq!(status_of(&delivery(json!({"read_at": "t"}))), SkipStatus::Read);
        assert_eq!(
            status_of(&delivery(json!({"state": "replied", "replied_at": "t"}))),
            SkipStatus::Replied
        );
        assert_eq!(
            status_of(&json!({"confirmation": "unavailable", "deliveries": []})),
            SkipStatus::Accepted
        );
    }

    #[test]
    fn a_status_never_goes_back() {
        assert_eq!(later(SkipStatus::Delivered, SkipStatus::Failed), SkipStatus::Delivered);
        assert_eq!(later(SkipStatus::Accepted, SkipStatus::Failed), SkipStatus::Failed);
        assert_eq!(later(SkipStatus::Read, SkipStatus::Delivered), SkipStatus::Read);
        assert_eq!(later(SkipStatus::Delivered, SkipStatus::Replied), SkipStatus::Replied);
    }
}
