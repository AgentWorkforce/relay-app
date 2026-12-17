//! The upload stages as the status popover lists them, and an action the
//! person just asked for (retry, compact) shown as under way until the
//! uploader's next status.

use super::capture::capture_is_paused;
use super::{
    capture_detail, capture_fraction, capture_is_active, grouped, StatusView, UploadSummary,
};
use crate::contract::account::Stage;
use agent_relay_node::relay::state::CaptureProgress;

impl StatusView {
    /// Records sent plus records waiting.
    pub fn total(&self) -> u64 {
        self.acknowledged + self.pending
    }

    /// The share of records sent: `0` with none, `1` with none waiting.
    pub fn progress(&self) -> f64 {
        match (self.total(), self.pending) {
            (0, _) => 0.0,
            (_, 0) => 1.0,
            (total, _) => self.acknowledged as f64 / total as f64,
        }
    }
}

/// Where one upload stage stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageState {
    Waiting,
    Active,
    Complete,
    Paused,
    Blocked,
}

/// Something the person can do to unblock a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageAction {
    /// Remove consumed records from the full upload journal
    /// (`uploader.compact`).
    Compact,
    /// Retry uploads a problem stopped (`uploader.retry`).
    Retry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UploadStage {
    pub title: &'static str,
    pub detail: String,
    pub state: StageState,
    /// Only present when the stage has a bounded total.
    pub fraction: Option<f64>,
    pub action: Option<StageAction>,
}

/// Whether the stages read the journal as full: not while the compaction
/// asked for runs, as on the Mac.
pub(super) fn journal_full(status: Option<&StatusView>, pending: Option<StageAction>) -> bool {
    status.is_some_and(|status| status.journal_full) && pending != Some(StageAction::Compact)
}

/// `stages` with the upload stage shown as under way for `pending`, and
/// the action no longer offered.
pub(super) fn show_pending(
    mut stages: [UploadStage; 3],
    pending: Option<StageAction>,
) -> [UploadStage; 3] {
    let under_way = |stage: &mut UploadStage, detail: &str| {
        stage.detail = detail.to_string();
        stage.state = StageState::Active;
        stage.fraction = None;
        stage.action = None;
    };
    match pending {
        None => {}
        Some(StageAction::Retry) => under_way(&mut stages[2], "Retrying uploads…"),
        Some(StageAction::Compact) => under_way(&mut stages[2], "Compacting the upload journal…"),
    }
    stages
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
    let journal_full = journal_full(status, pending);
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
                with_refused(
                    format!(
                        "{} records waiting to send",
                        grouped(status.map_or(0, |status| status.sendable))
                    ),
                    status,
                ),
            ),
            Some(Stage::UpToDate) if enabled > 0 && collecting.state != StageState::Complete => (
                StageState::Waiting,
                with_refused("Waiting for prepared session content".to_string(), status),
            ),
            Some(Stage::UpToDate) if enabled > 0 => (
                StageState::Complete,
                with_refused("Enabled sessions are up to date".to_string(), status),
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
    show_pending([reading, collecting, uploading], pending)
}

/// `detail` with the refused sessions' sentence after it: the other
/// sessions keep uploading, so the stage does not read as stopped.
fn with_refused(detail: String, status: Option<&StatusView>) -> String {
    match status.and_then(|status| status.refused.as_deref()) {
        Some(refused) => super::refused::then(&detail, refused),
        None => detail,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{row, view};
    use super::super::{upload_stages, SessionUploadState, UploadSummary};
    use super::*;
    use serde_json::json;

    #[test]
    fn an_action_asked_for_shows_its_stage_under_way() {
        let stopped = view(
            json!({"stage": "needs_attention", "stage_message": "Stopped.",
            "delivery": {"stopped": true, "failure_code": "invalid_payload"}}),
        );
        let summary = UploadSummary::new(&stopped, &[], 0);
        let offered = upload_stages(
            true,
            3,
            1,
            false,
            None,
            Some(&stopped),
            Some(&summary),
            None,
        );
        assert_eq!(offered[2].action, Some(StageAction::Retry));
        // Asked to retry, the stage is under way until the core answers.
        let retrying = upload_stages(
            true,
            3,
            1,
            false,
            None,
            Some(&stopped),
            Some(&summary),
            Some(StageAction::Retry),
        );
        assert_eq!(retrying[2].state, StageState::Active);
        assert_eq!(retrying[2].detail, "Retrying uploads…");
        assert_eq!(retrying[2].action, None);
        let full = view(json!({"journal_full": true}));
        let summary = UploadSummary::new(&full, &[], 0);
        let compacting = upload_stages(
            true,
            0,
            0,
            false,
            None,
            Some(&full),
            Some(&summary),
            Some(StageAction::Compact),
        );
        // As on the Mac: the journal no longer reads as full, and the
        // upload stage is the one under way.
        assert_eq!(compacting[1].state, StageState::Complete);
        assert_eq!(compacting[2].state, StageState::Active);
        assert_eq!(compacting[2].detail, "Compacting the upload journal…");
        assert_eq!(compacting[2].action, None);
    }

    /// A refused session with 4 records waiting.
    fn refused(source: &str, id: &str) -> serde_json::Value {
        json!({"source": source, "session_id": id, "reason": "receiver_rejected",
               "records": 4, "next_attempt_ms": 0})
    }

    /// The upload stage's detail for a status in `stage` with `refused`.
    fn upload_detail(stage: &str, refused: Vec<serde_json::Value>) -> String {
        let full = stage == "journal_full";
        let stage = if full { "uploading" } else { stage };
        let status = view(json!({"stage": stage, "journal_full": full,
            "delivery": {"pending_records": 20, "refused_sessions": refused}}));
        let summary = UploadSummary::new(&status, &[], 0);
        let stages = upload_stages(true, 3, 1, false, None, Some(&status), Some(&summary), None);
        stages[2].detail.clone()
    }

    #[test]
    fn the_upload_stage_names_one_refused_session() {
        assert_eq!(
            upload_detail("uploading", vec![refused("claude", "0123456789abcdef")]),
            "16 records waiting to send. The server refused uploads from claude 01234567 \
             (receiver rejected). Its records are kept and retried automatically; other \
             sessions keep uploading."
        );
        assert_eq!(
            upload_detail("up_to_date", vec![refused("claude", "0123456789abcdef")]),
            "Enabled sessions are up to date. The server refused uploads from claude 01234567 \
             (receiver rejected). Its records are kept and retried automatically; other \
             sessions keep uploading."
        );
    }

    #[test]
    fn the_upload_stage_counts_refused_sessions_past_three() {
        let sessions = ["aaaaaaaa1", "bbbbbbbb2", "cccccccc3", "dddddddd4"]
            .map(|id| refused("codex", id))
            .to_vec();
        assert_eq!(
            upload_detail("uploading", sessions),
            "4 records waiting to send. The server refused uploads from 4 sessions: codex \
             aaaaaaaa, codex bbbbbbbb, codex cccccccc and 1 more (receiver rejected). Their \
             records are kept and retried automatically; other sessions keep uploading."
        );
    }

    #[test]
    fn a_refused_session_without_an_id_is_named_by_its_source() {
        assert_eq!(
            upload_detail("up_to_date", vec![refused("cursor", "")]),
            "Enabled sessions are up to date. The server refused uploads from cursor \
             (receiver rejected). Its records are kept and retried automatically; other \
             sessions keep uploading."
        );
    }

    #[test]
    fn other_upload_stages_leave_refused_sessions_unsaid() {
        for stage in [
            "paused",
            "offline",
            "not_running",
            "needs_attention",
            "preparing",
        ] {
            let detail = upload_detail(stage, vec![refused("claude", "0123456789abcdef")]);
            assert!(!detail.contains("refused"), "{stage}: {detail}");
        }
        let full = upload_detail("journal_full", vec![refused("claude", "0123456789abcdef")]);
        assert_eq!(full, "Upload journal full");
        assert_eq!(
            upload_detail("uploading", vec![]),
            "20 records waiting to send"
        );
    }

    /// The refused sessions' records are not waiting to send, and the count
    /// never goes below none.
    #[test]
    fn the_waiting_count_leaves_out_refused_records() {
        let status = view(
            json!({"stage": "uploading", "delivery": {"pending_records": 3,
            "refused_sessions": [refused("claude", "a"), refused("codex", "b")]}}),
        );
        assert_eq!(status.sendable, 0);
        let status = view(
            json!({"stage": "uploading", "delivery": {"pending_records": 9,
            "refused_sessions": [refused("claude", "a")]}}),
        );
        assert_eq!(status.sendable, 5);
    }

    /// A stopped job never retries on its own, so rows say so and the upload
    /// stage offers the retry instead of claiming one is coming.
    #[test]
    fn stopped_uploads_offer_a_retry() {
        let stopped = view(json!({"stage": "needs_attention",
            "stage_message": "An upload could not be prepared safely.",
            "delivery": {"stopped": true, "failure_code": "invalid_payload"}}));
        assert!(stopped.can_retry);
        let queued = row(json!({"included": true, "status": "queued"}));
        let state = SessionUploadState::of(&queued, Some(&stopped));
        assert_eq!(state, SessionUploadState::Stopped);
        assert_eq!(state.title(), "Upload stopped");
        assert!(state.is_pending());
        let summary = UploadSummary::new(&stopped, &[], 0);
        let stages = upload_stages(
            true,
            3,
            1,
            false,
            None,
            Some(&stopped),
            Some(&summary),
            None,
        );
        assert_eq!(stages[2].state, StageState::Blocked);
        assert_eq!(stages[2].action, Some(StageAction::Retry));

        // Signing in again, not a retry, fixes an expired upload sign-in.
        let sign_in = view(
            json!({"stage": "needs_attention", "stage_message": "Sign in again.",
            "delivery": {"stopped": true, "failure_code": "authentication_required"}}),
        );
        assert!(!sign_in.can_retry);
        let summary = UploadSummary::new(&sign_in, &[], 0);
        let stages = upload_stages(
            true,
            3,
            1,
            false,
            None,
            Some(&sign_in),
            Some(&summary),
            None,
        );
        assert_eq!(stages[2].action, None);
        // A retrying failure is still waiting to retry.
        let stalled = view(json!({"stage": "needs_attention", "stage_message": "Stalled."}));
        assert_eq!(
            SessionUploadState::of(&queued, Some(&stalled)),
            SessionUploadState::Blocked
        );
        assert!(!stalled.can_retry);
    }

    /// A transient failure that has lasted waits out its backoff on its own,
    /// and Retry tries again at once; a rate limit only waits. As on the Mac.
    #[test]
    fn a_lasting_transient_failure_offers_a_retry_and_a_rate_limit_does_not() {
        let transient = view(json!({"stage": "needs_attention",
            "stage_message": "The upload service is temporarily unavailable.",
            "delivery": {"stopped": false, "failure_code": "transient"}}));
        assert!(transient.can_retry);
        let queued = row(json!({"included": true, "status": "queued"}));
        assert_eq!(
            SessionUploadState::of(&queued, Some(&transient)),
            SessionUploadState::Blocked
        );
        let summary = UploadSummary::new(&transient, &[], 0);
        let stages = upload_stages(
            true,
            3,
            1,
            false,
            None,
            Some(&transient),
            Some(&summary),
            None,
        );
        assert_eq!(stages[2].action, Some(StageAction::Retry));

        let limited = view(json!({"stage": "needs_attention",
            "stage_message": "The upload service asked to slow down.",
            "delivery": {"stopped": false, "failure_code": "rate_limited"}}));
        assert!(!limited.can_retry);
        // A transient failure still making progress is a calm upload.
        let calm = view(json!({"stage": "uploading",
            "delivery": {"stopped": false, "failure_code": "transient"}}));
        assert!(!calm.can_retry);
        // An older ai-hist uploader's hold offers Retry for after its removal.
        let held = view(json!({"stage": "needs_attention",
            "stage_message": "An older ai-hist uploader is still scheduled.",
            "delivery": {"stopped": false, "failure_code": "legacy_uploader_active"}}));
        assert!(held.can_retry);
    }
}

/// A stage's headline.
pub fn stage_headline(stage: Stage) -> &'static str {
    match stage {
        Stage::NotRunning => "Not running",
        Stage::Paused => "Paused",
        Stage::NeedsAttention => "Needs attention",
        Stage::Conflict => "Delivery conflict",
        Stage::Offline => "Offline — retrying",
        Stage::Preparing => "Checking for updates",
        Stage::Uploading => "Uploading…",
        Stage::UpToDate => "Up to date",
    }
}

/// A stage's detail, given the core's sentence for it.
pub(super) fn stage_detail(stage: Stage, message: Option<&str>) -> Option<&str> {
    match stage {
        Stage::NotRunning => Some("Agent Relay is starting the uploader again."),
        Stage::Paused => Some("Nothing is uploaded until you resume."),
        Stage::NeedsAttention => Some(message.unwrap_or("Uploads need attention.")),
        Stage::Conflict => {
            Some(message.unwrap_or(
                "Receiver-proven records were quarantined. Inspect conflicts for repair.",
            ))
        }
        Stage::Offline => Some(message.unwrap_or("Agent Relay will try again shortly.")),
        Stage::Preparing => Some("Checking session changes in the background."),
        Stage::Uploading => message,
        Stage::UpToDate => Some("Monitoring for new session activity."),
    }
}
