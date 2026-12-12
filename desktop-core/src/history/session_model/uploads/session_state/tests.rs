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

/// Review finding: the search "Not uploading" sends `upload:local`, which
/// matched only the exact Local state and so hid deleted sessions.
#[test]
fn the_not_uploading_search_includes_a_session_deleted_in_agent_relay() {
    let upload = serde_json::from_value(json!({"source":"codex", "session_id":"one", "title":"Gone", "included":false, "is_agent":false, "status":"deleted"})).unwrap();
    let local = serde_json::from_value(json!({"target":{"kind":"codex", "id":"one"}, "title":"Gone", "live":false, "suggested_name":"session"})).unwrap();
    let row = crate::history::session_model::merge_local_sessions(&[upload], &[local]).remove(0);
    let query = crate::history::session_model::LocalSessionQuery::new("upload:local");
    assert!(query.matches(&row, Some(SessionUploadState::Deleted)));
    assert!(query.matches(&row, Some(SessionUploadState::Local)));
    assert!(!query.matches(&row, Some(SessionUploadState::Uploaded)));
    let deleted = crate::history::session_model::LocalSessionQuery::new("upload:deleted");
    assert!(!deleted.matches(&row, Some(SessionUploadState::Local)));
}
