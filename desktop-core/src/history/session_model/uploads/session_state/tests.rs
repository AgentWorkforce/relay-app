use super::super::SessionFilter;
use super::*;
use serde_json::json;

fn session(status: &str, included: bool) -> UploadSession {
    serde_json::from_value(json!({
        "source": "claude", "session_id": "s", "title": "t", "cwd": null, "git_branch": null,
        "first_activity_ms": null, "last_activity_ms": null, "is_agent": false,
        "included": included, "status": status,
    }))
    .unwrap()
}

/// A session Agent Relay reported erased reads as deleted, before any of the
/// uploader's own states; it is not in progress and lists under Not uploading.
#[test]
fn a_session_deleted_in_agent_relay_is_not_uploading() {
    for included in [false, true] {
        assert_eq!(
            SessionUploadState::of(&session("deleted", included), None),
            SessionUploadState::Deleted
        );
    }
    assert_eq!(
        SessionUploadState::of(&session("not_shared", false), None),
        SessionUploadState::Local
    );
    let deleted = SessionUploadState::Deleted;
    assert_eq!(deleted.title(), "Deleted in Agent Relay");
    assert_eq!(deleted.icon_title(), "Deleted in Agent Relay");
    assert!(deleted
        .detail()
        .starts_with("Deleted in Agent Relay, so it is not uploading."));
    assert_eq!(deleted.symbol(), "stop.circle");
    assert_eq!(deleted.pipeline_progress(), None);
    assert!(!deleted.is_pending());
    assert!(SessionFilter::Local.matches(deleted));
    assert!(!SessionFilter::Pending.matches(deleted));
    assert!(!SessionFilter::Uploaded.matches(deleted));
}
