//! Session uploads in words: the sharing modes, `uploader.status` as the
//! header and tray say it, each session's upload state, the Sessions
//! filters and the reading → collecting → uploading stages.

use super::{capitalized, grouped, search_matches, session_project, sessions_noun};
use crate::contract::account::{ClaudeCloudHealth, UploadSession, UploadShareStatus, UploaderStatus};
use agent_relay_node::relay::state::CaptureProgress;
use crate::contract::account::{SharingMode, Stage};
use crate::history::operator_policy::{delete_allowed_in, uploads_operator_run_in};

mod stages;
pub use stages::{stage_headline, StageAction, StageState, UploadStage};
use stages::stage_detail;
mod session_state;
pub use session_state::{
    opt_in_reason, upload_detail, upload_label, uploads_in, SessionUploadState, OPT_IN_DETAIL,
};
mod capture;
use capture::capture_is_paused;
pub use capture::{capture_detail, capture_fraction, capture_headline, capture_is_active};
mod sharing_replay;
pub use sharing_replay::{SHARING_REPLAY_ACTION, SHARING_REPLAY_DETAIL, SHARING_REPLAY_TITLE};
mod sharing_modes;
pub use sharing_modes::{SharingModeText, SHARING_DISPLAY_ORDER};

/// `uploader.status` in words. The core decides the stage; this only
/// names it.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusView {
    pub stage: Stage,
    pub headline: String,
    pub detail: Option<String>,
    pub acknowledged: u64,
    pub pending: u64,
    pub quarantined: u64,
    pub paused: bool,
    pub sharing_mode: SharingMode,
    pub upgrading: bool,
    /// The install's directory, which holds `collector.log`.
    pub directory: Option<String>,
    pub journal_full: bool,
    /// A problem that is not retried on its own stopped uploads.
    pub stopped: bool,
    /// Retrying is what the person can do about the stop. A sign-in failure
    /// is fixed by signing in, not by retrying.
    pub can_retry: bool,
    pub shared_sessions: u64,
    pub total_sessions: u64,
    pub last_upload_ms: Option<i64>,
    pub claude_cloud: Option<ClaudeCloudHealth>,
    /// The upload policy the workspace's operator enforces; the person
    /// cannot change it.
    pub enforced_sharing: Option<SharingMode>,
    /// Uploads wait until the operator's upload policy can be read; the
    /// person cannot change the upload policy meanwhile.
    pub uploads_withheld: bool,
    /// The operator runs uploads; pause and resume are removed.
    pub uploads_operator_run: bool,
    /// The person may delete their sessions from Cloud; when the operator
    /// withdraws it, every delete control is removed.
    pub can_delete_from_cloud: bool,
    /// The sharing mode the organization suggests while the person has not
    /// chosen one; shown only, never applied.
    pub suggested_sharing: Option<SharingMode>,
    /// The Cloud workspace the install uploads to, for links to its
    /// uploaded sessions.
    pub upload_workspace: Option<String>,
    /// Upload policy still decides which sessions join the relay by
    /// themselves (an upgraded install not yet chosen); `None` from a core
    /// where it always did.
    pub auto_connect_follows_upload_policy: Option<bool>,
}

impl StatusView {
    pub fn new(status: &UploaderStatus) -> StatusView {
        let delivery = &status.delivery;
        let stage = status.stage;
        let message = status
            .stage_message
            .as_deref()
            .filter(|message| !message.is_empty());
        let skipped = delivery.skipped_records;
        let quarantined = delivery.quarantined_records;
        let (headline, detail) = if stage == Stage::UpToDate
            && status.sharing_mode == SharingMode::Selected
            && status.sessions.total > 0
            && status.sessions.shared == 0
        {
            (
                "Choose sessions to upload".to_string(),
                Some(
                    "No sessions are enabled for upload. Select sessions below to get started."
                        .to_string(),
                ),
            )
        } else if status.collector_replacing && stage == Stage::Preparing {
            (
                "Replacing the uploader".to_string(),
                Some("The updated uploader will resume automatically when the current capture stops.".to_string()),
            )
        } else if status.upgrading && stage == Stage::Preparing {
            (
                "Upgrading local history".to_string(),
                Some(
                    message
                        .unwrap_or("Uploads continue when the upgrade finishes.")
                        .to_string(),
                ),
            )
        } else if stage == Stage::Preparing && !delivery.bootstrap_complete {
            (
                "Preparing uploads".to_string(),
                Some(
                    "Preparing enabled sessions. Upload completion has not been confirmed yet."
                        .to_string(),
                ),
            )
        } else {
            let detail = if stage == Stage::Conflict {
                Some(message.map(str::to_string).unwrap_or_else(|| {
                    format!("{quarantined} records quarantined after a receiver conflict. Other records can continue uploading.")
                }))
            } else if matches!(stage, Stage::UpToDate | Stage::Uploading) && skipped > 0 {
                let skipped_detail = if skipped == 1 {
                    "1 record was skipped during upload.".to_string()
                } else {
                    format!("{skipped} records were skipped during upload.")
                };
                match message {
                    Some(message) if stage == Stage::Uploading => {
                        Some(format!("{message} {skipped_detail}"))
                    }
                    _ => Some(skipped_detail),
                }
            } else {
                stage_detail(stage, message).map(str::to_string)
            };
            (stage_headline(stage).to_string(), detail)
        };
        StatusView {
            stage,
            headline,
            detail,
            acknowledged: delivery.acknowledged_records,
            pending: delivery.pending_records,
            quarantined,
            paused: status.paused,
            sharing_mode: status.sharing_mode,
            upgrading: status.upgrading,
            directory: status.directory.clone(),
            journal_full: status.journal_full,
            stopped: session_state::stopped(status),
            can_retry: session_state::can_retry(status),
            shared_sessions: status.sessions.shared,
            total_sessions: status.sessions.total,
            last_upload_ms: delivery.last_acknowledged_ms,
            claude_cloud: status.claude_cloud.clone(),
            enforced_sharing: crate::history::operator_policy::enforced_sharing_in(
                &status.enforced_settings,
            ),
            uploads_withheld: status.uploads_withheld,
            uploads_operator_run: uploads_operator_run_in(&status.enforced_settings),
            can_delete_from_cloud: delete_allowed_in(&status.enforced_settings),
            suggested_sharing: status.suggested_sharing_mode,
            upload_workspace: status.workspace_id.clone(),
            auto_connect_follows_upload_policy: status.auto_connect.map(|a| a.follows_upload_policy),
        }
    }
}

// One `uploader.sessions.list` row.

/// `SOURCE:ID`, the key the uploader takes.
pub fn session_key(session: &UploadSession) -> String {
    format!("{}:{}", session.source, session.session_id)
}

/// The local title on one line, else the id.
pub fn session_title(session: &UploadSession) -> String {
    let title = session
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        session.session_id.clone()
    } else {
        title
    }
}

/// The Sessions search field: title, id, project and source, ignoring
/// case; empty matches all.
pub fn session_matches(session: &UploadSession, query: &str) -> bool {
    let fields = [
        session_title(session),
        session.title.clone(),
        session_key(session),
        session_project(session),
        session.source.clone(),
    ];
    search_matches(query, fields.iter().map(String::as_str))
}

/// The Sessions sidebar's filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionFilter {
    All,
    Pending,
    Uploaded,
    Local,
}

impl SessionFilter {
    /// The order the sidebar lists them in.
    pub const ALL: [SessionFilter; 4] = [
        SessionFilter::All,
        SessionFilter::Pending,
        SessionFilter::Uploaded,
        SessionFilter::Local,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SessionFilter::All => "All sessions",
            SessionFilter::Pending => "In progress",
            SessionFilter::Uploaded => "Uploaded",
            SessionFilter::Local => "Not uploading",
        }
    }

    pub fn matches(self, state: SessionUploadState) -> bool {
        match self {
            SessionFilter::All => true,
            SessionFilter::Pending => state.is_pending(),
            SessionFilter::Uploaded => state == SessionUploadState::Uploaded,
            SessionFilter::Local => state == SessionUploadState::Local,
        }
    }
}

/// Upload status beside what the person just asked for. A request is not
/// permission confirmed by the uploader, nor proof of delivery.
#[derive(Clone, Debug, PartialEq)]
pub struct UploadSummary {
    pub stage: Stage,
    pub headline: String,
    pub detail: String,
    /// `3 sessions enabled`, or `1 session chosen` while a request is open.
    pub selection: String,
}

impl UploadSummary {
    /// `requesting` is how many sessions the person just asked to upload.
    pub fn new(
        status: &StatusView,
        sessions: &[UploadSession],
        requesting: usize,
    ) -> UploadSummary {
        let included = sessions.iter().filter(|session| session.included).count();
        let enabled = (status.shared_sessions as usize).max(included);
        let selection = if requesting == 0 {
            format!(
                "{} {} enabled",
                grouped(enabled as u64),
                sessions_noun(enabled)
            )
        } else {
            format!(
                "{} {} chosen",
                grouped(requesting as u64),
                sessions_noun(requesting)
            )
        };
        let summary = |stage: Stage, headline: String, detail: String| UploadSummary {
            stage,
            headline,
            detail,
            selection: selection.clone(),
        };
        if matches!(
            status.stage,
            Stage::Paused
                | Stage::NotRunning
                | Stage::Offline
                | Stage::NeedsAttention
                | Stage::Conflict
        ) {
            let extra = if requesting == 0 {
                ""
            } else {
                " Your upload selection is being prepared."
            };
            return summary(
                status.stage,
                status.headline.clone(),
                format!("{}{extra}", status.detail.as_deref().unwrap_or("")),
            );
        }
        if requesting > 0 {
            return summary(
                Stage::Preparing,
                format!("Preparing {requesting} {}", sessions_noun(requesting)),
                "Uploading starts automatically after preparation. A large history can take a few minutes; you can leave this window open to follow progress.".to_string(),
            );
        }
        let pending = sessions.iter().any(|session| {
            session.included
                && !matches!(
                    session.status,
                    UploadShareStatus::Uploaded | UploadShareStatus::Checking
                )
        });
        let checking = sessions
            .iter()
            .filter(|session| session.included && session.status == UploadShareStatus::Checking)
            .count();
        let up_to_date = status.stage == Stage::UpToDate;
        if up_to_date && pending {
            return summary(
                Stage::Preparing,
                "Waiting for upload confirmation".to_string(),
                "Your sessions are enabled for upload. Each row will show Uploaded when the uploader confirms it is up to date.".to_string(),
            );
        }
        if up_to_date && checking > 0 {
            return summary(
                status.stage,
                "Confirming upload status".to_string(),
                format!(
                    "The uploader is up to date. Agent Relay is still confirming {} {}; each row updates when checked.",
                    grouped(checking as u64),
                    sessions_noun(checking)
                ),
            );
        }
        if up_to_date && enabled > 0 {
            return summary(
                status.stage,
                "Uploads up to date".to_string(),
                "New changes to enabled sessions upload automatically.".to_string(),
            );
        }
        summary(
            status.stage,
            status.headline.clone(),
            status.detail.clone().unwrap_or_else(|| {
                "Sending session data. Each row will show Uploaded when its upload is confirmed."
                    .to_string()
            }),
        )
    }
}

/// Reading, collecting and uploading as independent stages: local capture
/// can continue while enabled sessions upload.
pub fn upload_stages(
    catalog_ready: bool,
    loaded_sessions: usize,
    enabled_sessions: usize,
    preparing_history: bool,
    capture: Option<&CaptureProgress>,
    status: Option<&StatusView>,
    summary: Option<&UploadSummary>,
    pending: Option<StageAction>,
) -> [UploadStage; 3] {
    let journal_full = stages::journal_full(status, pending);
    // Stopped uploads wait for the person, so their stage offers the retry.
    let retry = status.is_some_and(|status| status.can_retry);
    let ready = |yes: StageState, no: StageState| if catalog_ready { yes } else { no };
    let reading = UploadStage {
        title: "Reading sessions",
        detail: if catalog_ready {
            format!("{} sessions loaded", grouped(loaded_sessions as u64))
        } else {
            "Finding local sessions…".to_string()
        },
        state: ready(StageState::Complete, StageState::Active),
        fraction: catalog_ready.then_some(1.0),
        action: None,
    };

    let collecting = |detail: String, state: StageState, fraction: Option<f64>| UploadStage {
        title: "Collecting transcripts",
        detail,
        state,
        fraction,
        action: None,
    };
    let summary_stage = summary.map(|summary| summary.stage);
    let collecting = match capture {
        _ if journal_full => collecting(
            "Paused · Upload journal full".to_string(),
            StageState::Blocked,
            None,
        ),
        Some(capture) if capture_is_active(capture) => {
            let paused = capture_is_paused(capture);
            collecting(
                format!(
                    "{}{}",
                    if paused { "Retrying · " } else { "" },
                    capture_detail(capture)
                ),
                if paused {
                    StageState::Blocked
                } else {
                    StageState::Active
                },
                capture_fraction(capture),
            )
        }
        _ if preparing_history || summary_stage == Some(Stage::Preparing) => collecting(
            "Preparing session content for upload…".to_string(),
            StageState::Active,
            None,
        ),
        _ => collecting(
            if catalog_ready {
                "Local history is ready"
            } else {
                "Waiting for local history"
            }
            .to_string(),
            ready(StageState::Complete, StageState::Waiting),
            catalog_ready.then_some(1.0),
        ),
    };

    let enabled = enabled_sessions.max(status.map_or(0, |status| status.shared_sessions as usize));
    let summary_detail = || summary.map(|summary| summary.detail.clone());
    let (state, detail, action) = if journal_full {
        // A full journal stalls capture and delivery; compacting works
        // whether or not uploads are paused, so it outranks the rest. The
        // core's attention sentence can be an unrelated delivery failure,
        // so the stage names the journal itself.
        (
            StageState::Blocked,
            "Upload journal full".to_string(),
            Some(StageAction::Compact),
        )
    } else {
        let (state, detail) = match summary_stage {
            Some(Stage::Paused) => (
                StageState::Paused,
                "Paused · Resume uploads to continue".to_string(),
            ),
            Some(Stage::NotRunning | Stage::Offline | Stage::NeedsAttention) => (
                StageState::Blocked,
                summary_detail().unwrap_or_else(|| "Waiting to retry".to_string()),
            ),
            Some(Stage::Conflict) => (
                StageState::Active,
                summary_detail().unwrap_or_else(|| "Delivery conflicts need review".to_string()),
            ),
            Some(Stage::Uploading) => (
                StageState::Active,
                format!(
                    "{} records waiting to send",
                    grouped(status.map_or(0, |status| status.pending))
                ),
            ),
            Some(Stage::UpToDate) if enabled > 0 && collecting.state != StageState::Complete => (
                StageState::Waiting,
                "Waiting for prepared session content".to_string(),
            ),
            Some(Stage::UpToDate) if enabled > 0 => (
                StageState::Complete,
                "Enabled sessions are up to date".to_string(),
            ),
            Some(Stage::Preparing) => (
                StageState::Waiting,
                "Waiting for prepared session content".to_string(),
            ),
            _ => (
                StageState::Waiting,
                if status.is_none() {
                    "Checking uploader…"
                } else {
                    "Select sessions to upload"
                }
                .to_string(),
            ),
        };
        (state, detail, retry.then_some(StageAction::Retry))
    };
    // Acknowledged records are lifetime totals, not progress for this
    // upload, so sending stays indeterminate until it completes.
    let uploading = UploadStage {
        title: "Uploading to server",
        detail,
        state,
        fraction: (state == StageState::Complete).then_some(1.0),
        action,
    };
    stages::show_pending([reading, collecting, uploading], pending)
}

/// The Cloud page of an uploaded session; the id is one path segment. The
/// session's history `source` and the Cloud `workspace` it was uploaded to,
/// when known, go in the query: without them Cloud reads the session in the
/// browser's current workspace and has to guess its source.
pub fn cloud_session_url(
    site_url: &str,
    session_id: &str,
    source: Option<&str>,
    workspace: Option<&str>,
) -> Option<String> {
    if session_id.is_empty() {
        return None;
    }
    let origin = super::origin(site_url)?;
    let mut url = format!("{origin}/cloud/dashboard/sessions/{}", url_component(session_id));
    let query: Vec<String> = [("source", source), ("workspace", workspace)]
        .into_iter()
        .filter_map(|(name, value)| {
            let value = value.map(str::trim).filter(|value| !value.is_empty())?;
            Some(format!("{name}={}", url_component(value)))
        })
        .collect();
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    Some(url)
}

/// `value` percent-encoded but for RFC 3986's unreserved characters.
fn url_component(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The Cloud page of a session that has finished uploading to `workspace`;
/// Cloud has no page for one that hasn't.
pub fn uploaded_session_url(
    site_url: &str,
    session: &UploadSession,
    workspace: Option<&str>,
) -> Option<String> {
    (SessionUploadState::of(session, None) == SessionUploadState::Uploaded)
        .then(|| {
            cloud_session_url(site_url, &session.session_id, Some(&session.source), workspace)
        })
        .flatten()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// An `uploader.status` answer: an idle uploader with nothing queued,
    /// with `changes` merged in. A `delivery` or `sessions` given replaces the
    /// default one; its missing counters read as zero.
    pub fn status(changes: Value) -> UploaderStatus {
        let mut value = json!({
            "stage": "up_to_date", "stage_message": null, "running": true, "paused": false,
            "sharing_mode": "new", "upgrading": false, "directory": "/home/a/.agentworkforce/probe/x",
            "collector_replacing": false, "collector_outdated": false, "needs_start": false,
            "journal_full": false, "stalled": false,
            "delivery": {"bootstrap_complete": true, "pending_records": 0, "acknowledged_records": 12},
            "sessions": {"total": 3, "shared": 2},
        });
        merge(&mut value, changes);
        let mut delivery = json!({
            "bootstrap_complete": false, "pending_records": 0, "acknowledged_records": 0,
            "skipped_records": 0, "quarantined_records": 0, "unqueued_changes": 0,
        });
        merge(&mut delivery, value["delivery"].take());
        value["delivery"] = delivery;
        let mut sessions = json!({"total": 0, "shared": 0, "excluded": 0});
        merge(&mut sessions, value["sessions"].take());
        value["sessions"] = sessions;
        agent_relay_node::relay::contract::reader::result::<crate::contract::method::UploaderStatus>(
            value,
        )
        .unwrap()
    }

    pub fn merge(base: &mut Value, changes: Value) {
        if let (Some(base), Value::Object(changes)) = (base.as_object_mut(), changes) {
            for (key, value) in changes {
                base.insert(key, value);
            }
        }
    }

    pub fn view(changes: Value) -> StatusView {
        StatusView::new(&status(changes))
    }

    pub fn row(changes: Value) -> UploadSession {
        let mut value = json!({
            "source": "codex", "session_id": "s", "title": "", "cwd": null, "git_branch": null,
            "first_activity_ms": null, "last_activity_ms": null, "is_agent": false,
            "included": false, "status": "not_shared",
        });
        merge(&mut value, changes);
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_claude_cloud_health_is_carried_into_the_view() {
        assert!(view(json!({})).claude_cloud.is_none());
        let health = view(json!({"claude_cloud": {
            "state": "needs_attention", "reason": "Sign in to Claude Code.", "at_ms": 5,
        }}))
        .claude_cloud
        .unwrap();
        assert_eq!(health.reason.as_deref(), Some("Sign in to Claude Code."));
        assert_eq!(health.at_ms, Some(5));
    }

    #[test]
    fn the_enforced_upload_policy_is_carried_into_the_view() {
        assert_eq!(view(json!({})).enforced_sharing, None);
        let status = status(json!({"enforced_settings": {"sharing_mode": "all"}}));
        assert_eq!(
            status
                .enforced_settings
                .get("sharing_mode")
                .map(String::as_str),
            Some("all")
        );
        assert_eq!(
            serde_json::to_value(&status).unwrap()["enforced_settings"],
            json!({"sharing_mode": "all"})
        );
        assert_eq!(
            StatusView::new(&status).enforced_sharing,
            Some(SharingMode::All)
        );
        assert!(!StatusView::new(&status).uploads_withheld);
    }

    #[test]
    fn operator_run_uploads_and_a_withdrawn_delete_are_carried_into_the_view() {
        let plain = view(json!({}));
        assert!(!plain.uploads_operator_run);
        assert!(plain.can_delete_from_cloud);
        let kept = view(json!({"enforced_settings": {
            "upload_control": "user", "user_retroactive_delete": "true",
        }}));
        assert!(!kept.uploads_operator_run);
        assert!(kept.can_delete_from_cloud);
        let managed = view(json!({"enforced_settings": {
            "upload_control": "operator", "user_retroactive_delete": "false",
        }}));
        assert!(managed.uploads_operator_run);
        assert!(!managed.can_delete_from_cloud);
        assert_eq!(managed.enforced_sharing, None);
    }

    #[test]
    fn withheld_uploads_are_carried_into_the_view() {
        assert!(!view(json!({})).uploads_withheld);
        let status = status(json!({"uploads_withheld": true}));
        assert!(status.uploads_withheld);
        assert_eq!(
            serde_json::to_value(&status).unwrap()["uploads_withheld"],
            json!(true)
        );
        assert!(StatusView::new(&status).uploads_withheld);
        assert_eq!(StatusView::new(&status).enforced_sharing, None);
    }

    #[test]
    fn titles_are_single_line_and_projects_are_the_folder() {
        let session = row(json!({"source": "codex", "session_id": "s1",
                                 "title": "First line\n  second", "cwd": "/home/a/Projects/relay/"}));
        assert_eq!(session_title(&session), "First line second");
        assert_eq!(session_project(&session), "relay");
        assert_eq!(session_key(&session), "codex:s1");
        assert_eq!(session_title(&row(json!({"title": "  "}))), "s");
        assert_eq!(session_project(&row(json!({"cwd": "/"}))), "");
        assert_eq!(session_project(&row(json!({}))), "");
    }

    #[test]
    fn status_wording_and_search() {
        let checking = row(json!({"included": true, "status": "checking"}));
        assert_eq!(SessionUploadState::of(&checking, None).title(), "Checking…");
        // A status this build does not know reads as the registry's fallback.
        let future = agent_relay_node::relay::contract::reader::result::<
            crate::contract::method::UploaderSessionsPreview,
        >(json!({"sessions": [{
            "source": "codex", "session_id": "a", "title": "", "cwd": null, "git_branch": null,
            "first_activity_ms": null, "last_activity_ms": null, "is_agent": false,
            "included": true, "status": "new_thing"}]}))
        .unwrap();
        assert_eq!(
            SessionUploadState::of(&future.sessions[0], None).title(),
            "Status unavailable"
        );
        let session = row(json!({"source": "claude", "session_id": "a", "title": "Fix login"}));
        assert!(session_matches(&session, "LOGIN"));
        assert!(session_matches(&session, "claude"));
        assert!(session_matches(&session, "claude:a"));
        assert!(session_matches(&session, " "));
        assert!(!session_matches(&session, "deploy"));
    }

    #[test]
    fn each_stage_is_named() {
        for (stage, headline) in [
            ("not_running", "Not running"),
            ("paused", "Paused"),
            ("needs_attention", "Needs attention"),
            ("offline", "Offline — retrying"),
            ("uploading", "Uploading…"),
            ("up_to_date", "Up to date"),
        ] {
            assert_eq!(view(json!({"stage": stage})).headline, headline);
        }
        assert_eq!(
            view(json!({"stage": "needs_attention"})).detail.as_deref(),
            Some("Uploads need attention.")
        );
    }

    #[test]
    fn the_cores_sentence_is_the_detail() {
        let attention =
            view(json!({"stage": "needs_attention", "stage_message": "Free up disk space."}));
        assert_eq!(attention.detail.as_deref(), Some("Free up disk space."));
        let retrying = view(json!({"stage": "uploading",
                                   "stage_message": "Server is slow; retrying. 42 sent, 17 queued."}));
        assert_eq!(
            retrying.detail.as_deref(),
            Some("Server is slow; retrying. 42 sent, 17 queued.")
        );
        let with_skip = view(json!({
            "stage": "uploading", "stage_message": "Server is slow; retrying. 42 sent, 17 queued.",
            "delivery": {"acknowledged_records": 42, "pending_records": 17, "skipped_records": 1},
        }));
        assert_eq!(
            with_skip.detail.as_deref(),
            Some(
                "Server is slow; retrying. 42 sent, 17 queued. 1 record was skipped during upload."
            )
        );
    }

    #[test]
    fn preparing_says_why() {
        let upgrading = view(json!({"stage": "preparing", "upgrading": true}));
        assert_eq!(upgrading.headline, "Upgrading local history");
        assert!(upgrading.upgrading);
        let replacing = view(json!({"stage": "preparing", "collector_replacing": true}));
        assert_eq!(replacing.headline, "Replacing the uploader");
        let first = view(json!({"stage": "preparing", "delivery": {"bootstrap_complete": false}}));
        assert_eq!(first.headline, "Preparing uploads");
        assert_eq!(
            first.detail.as_deref(),
            Some("Preparing enabled sessions. Upload completion has not been confirmed yet.")
        );
        assert_eq!(
            view(json!({"stage": "preparing"})).headline,
            "Checking for updates"
        );
    }

    #[test]
    fn progress_and_skipped_records() {
        let view_ = view(json!({"stage": "uploading", "delivery": {
            "acknowledged_records": 3, "pending_records": 1, "skipped_records": 2}}));
        assert_eq!((view_.total(), view_.progress()), (4, 0.75));
        assert_eq!(
            view_.detail.as_deref(),
            Some("2 records were skipped during upload.")
        );
        assert_eq!(view(json!({"delivery": {}})).progress(), 0.0);
    }

    #[test]
    fn conflict_is_named_and_counted_while_other_records_continue() {
        let conflict = view(json!({"stage": "conflict", "delivery": {
            "pending_records": 2, "quarantined_records": 1}}));
        assert_eq!(conflict.headline, "Delivery conflict");
        assert_eq!(conflict.quarantined, 1);
        assert!(conflict
            .detail
            .unwrap()
            .starts_with("1 records quarantined after a receiver conflict."));
    }

    #[test]
    fn selected_mode_with_nothing_shared_asks_for_a_choice() {
        let choose =
            view(json!({"sharing_mode": "selected", "sessions": {"total": 4, "shared": 0}}));
        assert_eq!(choose.headline, "Choose sessions to upload");
        assert_eq!(
            choose.detail.as_deref(),
            Some("No sessions are enabled for upload. Select sessions below to get started.")
        );
        assert_eq!(choose.sharing_mode, SharingMode::Selected);
    }

    #[test]
    fn unknown_stage_reads_as_the_fallback_and_directory_is_kept() {
        let future = view(json!({"stage": "from_the_future"}));
        assert_eq!(future.stage, Stage::Offline);
        assert_eq!(future.headline, "Offline — retrying");
        assert_eq!(
            future.directory.as_deref(),
            Some("/home/a/.agentworkforce/probe/x")
        );
    }

    #[test]
    fn upload_activity_fills_upward_then_fades_without_claiming_percent() {
        assert_eq!(SessionUploadState::Local.icon_title(), "Local only");
        assert_eq!(SessionUploadState::Uploading.icon_title(), "Uploading…");
        assert_eq!(SessionUploadState::Uploaded.icon_title(), "Uploaded");
        assert_eq!(upload_activity_frame(0.0, false), (0.0, 0.85));
        assert_eq!(upload_activity_frame(0.75, false), (0.5, 0.85));
        assert_eq!(upload_activity_frame(1.5, false), (1.0, 0.85));
        assert!((upload_activity_frame(1.65, false).1 - 0.425).abs() < 0.001);
        assert!((upload_activity_frame(2.55, false).0 - 0.5).abs() < 0.001);
        for time in [0.0, 0.75, 1.5, 1.65, 2.55] {
            assert_eq!(upload_activity_frame(time, true), (1.0, 0.85));
        }
    }

    #[test]
    fn upload_states_and_filters() {
        let running = view(json!({}));
        let paused = view(json!({"paused": true}));
        let state = |changes: Value, status: &StatusView| {
            SessionUploadState::of(&row(changes), Some(status))
        };
        assert_eq!(
            state(json!({"status": "uploaded", "included": true}), &paused),
            SessionUploadState::Uploaded
        );
        assert_eq!(
            state(json!({"status": "not_shared"}), &running),
            SessionUploadState::Local
        );
        assert_eq!(
            state(json!({"status": "queued", "included": true}), &paused),
            SessionUploadState::Paused
        );
        assert_eq!(
            state(json!({"status": "shared", "included": true}), &running),
            SessionUploadState::Preparing
        );
        assert_eq!(
            state(
                json!({"status": "queued", "included": true}),
                &view(json!({"stage": "offline"}))
            ),
            SessionUploadState::Blocked
        );
        assert_eq!(
            SessionUploadState::Uploaded.symbol(),
            "checkmark.circle.fill"
        );
        assert_eq!(SessionUploadState::Queued.pipeline_progress(), Some(0.5));
        assert_eq!(SessionUploadState::Local.pipeline_progress(), None);
        assert!(SessionFilter::Pending.matches(SessionUploadState::Queued));
        assert!(!SessionFilter::Pending.matches(SessionUploadState::Checking));
        assert!(SessionFilter::Local.matches(SessionUploadState::Local));
        assert!(SessionFilter::All.matches(SessionUploadState::Unknown));
        assert_eq!(
            SessionFilter::ALL.map(SessionFilter::title),
            ["All sessions", "In progress", "Uploaded", "Not uploading"]
        );
    }

    #[test]
    fn upload_stages_offer_compacting_a_full_journal() {
        let full = view(json!({"journal_full": true}));
        let summary = UploadSummary::new(&full, &[], 0);
        let stages = upload_stages(true, 0, 0, false, None, Some(&full), Some(&summary), None);
        assert_eq!(
            stages.each_ref().map(|stage| stage.state),
            [
                StageState::Complete,
                StageState::Blocked,
                StageState::Blocked
            ]
        );
        assert_eq!(stages[2].action, Some(StageAction::Compact));
        let capture = CaptureProgress {
            phase: "scanning".into(),
            source: "codex".into(),
            processed_files: 5,
            total_files: Some(10),
            sessions_captured: 2,
        };
        let capturing = upload_stages(false, 0, 0, false, Some(&capture), None, None, None);
        assert_eq!(capturing[1].fraction, Some(0.5));
        assert!(capturing[1]
            .detail
            .contains("Codex: 5 of 10 files processed"));
        assert_eq!(capturing[2].detail, "Checking uploader…");
        assert_eq!(capture_headline(&capture), "Reading local history");
    }

    #[test]
    fn enabled_sessions_complete_once_history_is_ready() {
        let ready = view(json!({}));
        let summary = UploadSummary::new(&ready, &[], 0);
        let stages = upload_stages(true, 3, 0, false, None, Some(&ready), Some(&summary), None);
        assert_eq!(stages[2].state, StageState::Complete);
        assert_eq!(stages[2].fraction, Some(1.0));
        let waiting = upload_stages(false, 0, 0, false, None, Some(&ready), Some(&summary), None);
        assert_eq!(waiting[2].detail, "Waiting for prepared session content");
    }

    #[test]
    fn upload_summary_says_what_was_asked_for() {
        let ready = view(json!({}));
        let rows = [row(
            json!({"session_id": "a", "included": true, "status": "queued"}),
        )];
        assert_eq!(
            UploadSummary::new(&ready, &rows, 0).headline,
            "Waiting for upload confirmation"
        );
        let asked = UploadSummary::new(&ready, &rows, 1);
        assert_eq!(
            (
                asked.stage,
                asked.headline.as_str(),
                asked.selection.as_str()
            ),
            (Stage::Preparing, "Preparing 1 session", "1 session chosen")
        );
        let paused = UploadSummary::new(&view(json!({"stage": "paused"})), &rows, 2);
        assert_eq!(
            paused.detail,
            "Nothing is uploaded until you resume. Your upload selection is being prepared."
        );
    }

    #[test]
    fn sharing_modes_are_worded_in_settings_order() {
        assert_eq!(
            SHARING_DISPLAY_ORDER.map(SharingModeText::title),
            [
                "Only sessions I choose",
                "Automatically upload new sessions",
                "Automatically upload all sessions, past and future"
            ]
        );
        assert_eq!(
            SharingMode::All.confirmation_action(),
            "Upload all past and future sessions"
        );
    }

    #[test]
    fn cloud_links_take_the_id_as_one_segment() {
        assert_eq!(
            cloud_session_url("https://agentrelay.com/x?y", "a/b", None, None).as_deref(),
            Some("https://agentrelay.com/cloud/dashboard/sessions/a%2Fb")
        );
        assert_eq!(
            cloud_session_url("http://user:pw@localhost:8787", "s", None, None).as_deref(),
            Some("http://localhost:8787/cloud/dashboard/sessions/s")
        );
        assert!(cloud_session_url("ftp://x", "a", None, None).is_none());
        assert!(cloud_session_url("https://agentrelay.com", "", Some("cursor"), None).is_none());
    }

    #[test]
    fn cloud_links_name_the_source_and_workspace() {
        assert_eq!(
            cloud_session_url(
                "https://agentrelay.com",
                "a b",
                Some("cursor"),
                Some("0f8fad5b-d9cb-469f-a165-70867728950e"),
            )
            .as_deref(),
            Some(
                "https://agentrelay.com/cloud/dashboard/sessions/a%20b\
                 ?source=cursor&workspace=0f8fad5b-d9cb-469f-a165-70867728950e"
            )
        );
        assert_eq!(
            cloud_session_url("https://agentrelay.com", "s", Some("a&b=c"), Some(" ")).as_deref(),
            Some("https://agentrelay.com/cloud/dashboard/sessions/s?source=a%26b%3Dc")
        );
        assert_eq!(
            cloud_session_url("https://agentrelay.com", "s", None, Some("w")).as_deref(),
            Some("https://agentrelay.com/cloud/dashboard/sessions/s?workspace=w")
        );
    }

    #[test]
    fn the_install_upload_workspace_is_carried_into_the_view() {
        assert_eq!(view(json!({"workspace_id": "w"})).upload_workspace.as_deref(), Some("w"));
        assert!(view(json!({})).upload_workspace.is_none());
    }

    #[test]
    fn only_uploaded_sessions_have_a_cloud_page() {
        let uploaded = row(json!({"session_id": "one", "included": true, "status": "uploaded"}));
        assert_eq!(
            uploaded_session_url("https://agentrelay.com", &uploaded, Some("w")).as_deref(),
            Some("https://agentrelay.com/cloud/dashboard/sessions/one?source=codex&workspace=w")
        );
        let local = row(json!({"session_id": "one"}));
        assert!(uploaded_session_url("https://agentrelay.com", &local, Some("w")).is_none());
    }

    #[test]
    fn a_waiting_session_says_when_it_uploads() {
        let waiting = row(json!({"included": true, "status": "waiting",
            "upload_hold_until_ms": 1_000_000}));
        let state = SessionUploadState::of(&waiting, None);
        assert_eq!(state, SessionUploadState::Waiting);
        assert!(state.is_pending());
        assert_eq!(
            upload_label(state, &waiting, 1_000_000 - 120_000),
            "Uploads in 2 min"
        );
        assert_eq!(
            upload_label(state, &waiting, 1_000_000 - 61_000),
            "Uploads in 2 min"
        );
        assert_eq!(upload_label(state, &waiting, 999_999), "Uploads in 1 min");
        assert_eq!(upload_label(state, &waiting, 2_000_000), "Uploads in 1 min");
        // Without the end, the state's own label.
        let unknown = row(json!({"included": true, "status": "waiting"}));
        assert_eq!(upload_label(state, &unknown, 0), state.icon_title());
        // A status this build does not know reads as unknown.
        let future = row(json!({"included": true, "status": "a_future_status"}));
        assert_eq!(future.status, UploadShareStatus::Unknown);
    }

    #[test]
    fn a_grok_bot_session_waiting_for_its_opt_in_says_why() {
        let waiting = row(json!({"source": "grok-bot", "included": false,
            "status": "not_shared", "upload_needs_opt_in": true}));
        assert!(waiting.upload_needs_opt_in);
        let state = SessionUploadState::of(&waiting, None);
        assert_eq!(state, SessionUploadState::Local);
        assert_eq!(opt_in_reason(state, &waiting), Some(OPT_IN_DETAIL));
        assert_eq!(
            upload_detail(state, &waiting),
            "Grok Bot sessions upload only when you turn them on."
        );
        // Absent on every other row, which keeps its state's own wording,
        // and never sent when false.
        let other = row(json!({"included": false, "status": "not_shared"}));
        assert!(!other.upload_needs_opt_in);
        assert_eq!(opt_in_reason(state, &other), None);
        assert_eq!(upload_detail(state, &other), state.detail());
        assert!(serde_json::to_value(&other)
            .unwrap()
            .get("upload_needs_opt_in")
            .is_none());
        // Once turned on, it reads as any uploading session.
        let on = row(json!({"source": "grok-bot", "included": true, "status": "queued"}));
        let state = SessionUploadState::of(&on, None);
        assert_eq!(opt_in_reason(state, &on), None);
    }
}

/// A repeating upward activity sweep, not a measured delivery percentage.
pub fn upload_activity_frame(elapsed: f64, reduce_motion: bool) -> (f64, f64) {
    if reduce_motion {
        return (1.0, 0.85);
    }
    let phase = elapsed.max(0.0) % 1.8;
    let fill = (phase / 1.5).min(1.0);
    let opacity = 0.85
        * if phase <= 1.5 {
            1.0
        } else {
            (1.8 - phase) / 0.3
        };
    (fill, opacity)
}
