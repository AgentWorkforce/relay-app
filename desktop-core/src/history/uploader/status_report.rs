//! `uploader.status`'s answer read from the probe's own status.

use super::sharing_report;
use crate::contract::account::{LegacyScheduleJob, SessionCounts, UploadDelivery, UploaderStatus};
use serde_json::Value;

/// `uploader.status`'s answer from the probe's `status --json` answer, with
/// the derived fields ([`super::with_derived`]) and the install's `directory`
/// merged in.
pub fn status_report(status: &Value) -> UploaderStatus {
    let flag = |value: &Value| value.as_bool().unwrap_or(false);
    let count = |value: &Value| value.as_i64().unwrap_or(0).max(0) as u64;
    let text = |value: &Value| value.as_str().map(str::to_string);
    let delivery = &status["delivery"];
    let sessions = &status["sessions"];
    UploaderStatus {
        running: flag(&status["running"]),
        paused: flag(&status["paused"]),
        sharing_mode: sharing_report::mode(status),
        workspace_capabilities: None,
        upload_policy_revision: status["upload_policy_revision"].as_i64(),
        directory: text(&status["directory"]),
        collector_replacing: flag(&status["collector_replacing"]),
        collector_outdated: flag(&status["collector_outdated"]),
        delivery: UploadDelivery {
            bootstrap_complete: flag(&delivery["bootstrap_complete"]),
            pending_records: count(&delivery["pending_records"]),
            acknowledged_records: count(&delivery["acknowledged_records"]),
            skipped_records: count(&delivery["skipped_records"]),
            quarantined_records: count(&delivery["quarantined_records"]),
            unqueued_changes: count(&delivery["unqueued_changes"]),
            last_acknowledged_ms: delivery["last_acknowledged_ms"].as_i64(),
            failure: failure_message(&delivery["failure"]),
            failure_code: serde_json::from_value(delivery["failure_code"].clone()).ok(),
            renewal_failure: serde_json::from_value(delivery["renewal_failure"].clone()).ok(),
            stopped: delivery["state"] == "blocked",
            legacy_schedule_jobs: legacy_schedule_jobs(status),
        },
        sessions: SessionCounts {
            total: count(&sessions["total"]),
            shared: count(&sessions["shared"]),
            excluded: count(&sessions["excluded"]),
        },
        stage: sharing_report::stage(status),
        stage_message: sharing_report::stage_message(status),
        needs_start: flag(&status["needs_start"]),
        journal_full: flag(&status["journal_full"]),
        upgrading: flag(&status["upgrading"]),
        stalled: flag(&status["stalled"]),
        claude_cloud: serde_json::from_value(status["claude_cloud"].clone()).ok(),
        enforced_settings: Default::default(),
        uploads_withheld: false,
        suggested_sharing_mode: None,
        workspace_id: None,
        auto_connect: None,
    }
}

#[cfg(test)]
mod capability_tests {
    use super::*;

    #[test]
    fn ordinary_status_never_advertises_the_held_removal_capability() {
        let status = status_report(&serde_json::json!({}));
        assert!(status.workspace_capabilities.is_none());
        let json = serde_json::to_value(status).unwrap();
        assert!(json.get("workspace_capabilities").is_none());
    }
}

/// The labels a probe status reports under
/// `last_cycle.legacy_schedules.jobs`, unknown ones dropped.
pub fn legacy_schedule_jobs(status: &Value) -> Vec<LegacyScheduleJob> {
    status["last_cycle"]["legacy_schedules"]["jobs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|job| serde_json::from_value(job.clone()).ok())
        .collect()
}

/// What a `delivery.failure` says: the probe sends a sentence, or an object
/// carrying one.
pub fn failure_message(failure: &Value) -> Option<String> {
    match failure {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Object(object) => Some(
            ["message", "reason", "error"]
                .iter()
                .find_map(|key| object.get(*key).and_then(Value::as_str))
                .unwrap_or("Uploads reported a problem.")
                .to_string(),
        ),
        _ => Some("Uploads reported a problem.".into()),
    }
}
