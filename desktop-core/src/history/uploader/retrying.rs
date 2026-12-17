//! How `derive` tells an uploader that is retrying a slow receiver from one
//! that stopped trying.
use serde_json::Value;

/// Records have waited with nothing confirmed and nothing tried for
/// `SUSTAINED_FAILURE_MS`. An uploader still sending is not stalled: a
/// receiver that keeps answering 429 or 503 is slow, which the failure's own
/// stage reports.
pub(super) fn stopped_trying(delivery: &Value, pending: i64, now_ms: i64) -> bool {
    if refusing_all(delivery) {
        // Tried once per wait on its own: retrying, not stalled.
        return false;
    }
    let attempting = delivery["last_attempt_ms"]
        .as_i64()
        .is_some_and(|at| now_ms.saturating_sub(at) < crate::history::delivery_status::SUSTAINED_FAILURE_MS);
    !attempting
        && crate::history::delivery_status::delivery_is_stalled(
            pending,
            delivery["last_acknowledged_ms"].as_i64(),
            delivery["oldest_pending_ms"].as_i64(),
            now_ms,
        )
}

/// The pending records this computer may send now: a refused session's
/// records wait for their own retry, and the rest decide the stage.
pub(super) fn sendable(delivery: &Value) -> i64 {
    let refused = delivery["refused_sessions"]
        .as_array()
        .into_iter()
        .flatten();
    let refused = refused
        .filter_map(|session| session["records"].as_i64())
        .sum::<i64>();
    (delivery["pending_records"].as_i64().unwrap_or(0) - refused).max(0)
}

/// A failure retried on its own: a transient one, or a rate limit, the
/// receiver pacing uploads at the time it names.
pub(super) fn retried(failure_code: &str) -> bool {
    matches!(failure_code, "transient" | "rate_limited")
}

/// The calm sentence while a retried failure is not sustained.
pub(super) fn message(delivery: &Value, failure_code: &str, pending: i64) -> String {
    if refusing_all(delivery) {
        return format!(
            "The server is refusing every upload; retrying automatically. {pending} queued."
        );
    }
    let sent = delivery["acknowledged_records"]
        .as_i64()
        .unwrap_or(0)
        .max(0);
    let pace = if failure_code == "rate_limited" {
        "busy"
    } else {
        "slow"
    };
    format!("Server is {pace}; retrying. {sent} sent, {pending} queued.")
}

/// The receiver refuses every session: one is tried per wait and nothing
/// new is sent until it accepts one.
fn refusing_all(delivery: &Value) -> bool {
    delivery["refusing_all"].is_string()
}

/// Whether the stage is retrying progress: a retried failure that is not
/// sustained (`transient`), or a receiver refusing everything, which is
/// retried on its own and never up to date or stopped.
pub(super) fn progress(delivery: &Value, transient: bool) -> bool {
    transient || refusing_all(delivery)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_refused_sessions_records_are_not_sendable() {
        let delivery = json!({"bootstrap_complete": true, "pending_records": 9, "refused_sessions": [{"records": 4}, {"records": 5}]});
        assert_eq!(super::sendable(&delivery), 0);
        assert_eq!(super::sendable(&json!({"pending_records": 3})), 3);
        let status = json!({"running": true, "delivery": delivery});
        assert_eq!(super::super::derive(&status)["stage"], "up_to_date");
    }

    #[test]
    fn a_receiver_refusing_everything_is_retrying_not_up_to_date_or_stalled() {
        // Records wait a day with nothing confirmed and only hourly probes:
        // still retrying on its own, with no Retry needed.
        let now = crate::history::delivery_status::now();
        let delivery = json!({"bootstrap_complete": true, "pending_records": 9,
            "refusing_all": "invalid_payload", "oldest_pending_ms": now - 86_400_000,
            "last_attempt_ms": now - 7_200_000,
            "refused_sessions": [{"records": 4}, {"records": 3}]});
        let status = json!({"running": true, "delivery": delivery});
        let derived = super::super::derive(&status);
        assert_eq!(derived["stage"], "uploading");
        assert_eq!(derived["stalled"], false);
        assert_eq!(
            derived["stage_message"],
            "The server is refusing every upload; retrying automatically. 2 queued."
        );
    }
}
