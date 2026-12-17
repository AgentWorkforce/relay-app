//! A session row's upload state, and when uploads are stopped rather than
//! waiting to retry.
use super::StatusView;
use crate::contract::account::{DeliveryFailureCode, UploadSession, UploadShareStatus, UploaderStatus};
use crate::contract::account::Stage;

/// A problem that is not retried on its own stopped uploads.
pub(super) fn stopped(status: &UploaderStatus) -> bool {
    status.stage == Stage::NeedsAttention && status.delivery.stopped
}

/// Retrying is what the person can do about the stop, or about a transient
/// failure that has lasted: Retry tries the receiver again at once instead of
/// after the backoff. A rate limit waits as the receiver asked, and a sign-in
/// failure is fixed by signing in, not by retrying.
pub(super) fn can_retry(status: &UploaderStatus) -> bool {
    let sign_in = Some(DeliveryFailureCode::AuthenticationRequired);
    // A lasting transient failure, or an older ai-hist uploader's hold: both
    // wait out a backoff that Retry ends at once. As on the Mac.
    let transient = status.stage == Stage::NeedsAttention
        && matches!(
            status.delivery.failure_code,
            Some(DeliveryFailureCode::Transient | DeliveryFailureCode::LegacyUploaderActive)
        );
    (stopped(status) && status.delivery.failure_code != sign_in) || transient
}

/// A session row's upload state. Delivery is separate from permission to
/// upload: `shared` only proves permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionUploadState {
    Discovering,
    Local,
    Preparing,
    /// Held in the organization's oops window; see [`uploads_in`].
    Waiting,
    Queued,
    Uploading,
    Uploaded,
    Checking,
    Paused,
    Blocked,
    Stopped,
    /// The receiver refused this session; its records are retried on their
    /// own while the other sessions keep uploading.
    Refused,
    Unknown,
}

impl SessionUploadState {
    pub fn of(session: &UploadSession, status: Option<&StatusView>) -> SessionUploadState {
        match session.status {
            UploadShareStatus::Uploaded => return SessionUploadState::Uploaded,
            UploadShareStatus::Unknown => return SessionUploadState::Unknown,
            _ => {}
        }
        if !session.included {
            return SessionUploadState::Local;
        }
        if let Some(status) = status {
            if status.paused {
                return SessionUploadState::Paused;
            }
            // A problem that is not retried on its own stopped every upload.
            if status.stopped {
                return SessionUploadState::Stopped;
            }
            if matches!(
                status.stage,
                Stage::NotRunning | Stage::NeedsAttention | Stage::Offline
            ) {
                return SessionUploadState::Blocked;
            }
            if super::refused_reason(session, &status.refused_sessions).is_some() {
                return SessionUploadState::Refused;
            }
        }
        match session.status {
            UploadShareStatus::Uploaded => SessionUploadState::Uploaded,
            UploadShareStatus::Uploading => SessionUploadState::Uploading,
            UploadShareStatus::Queued => SessionUploadState::Queued,
            UploadShareStatus::Waiting => SessionUploadState::Waiting,
            UploadShareStatus::Shared => SessionUploadState::Preparing,
            UploadShareStatus::Checking => SessionUploadState::Checking,
            UploadShareStatus::NotShared | UploadShareStatus::Unknown => {
                SessionUploadState::Unknown
            }
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            SessionUploadState::Discovering => "Indexing",
            SessionUploadState::Local => "Not uploading",
            SessionUploadState::Preparing => "Preparing",
            SessionUploadState::Waiting => "Waiting to upload",
            SessionUploadState::Queued => "Queued",
            SessionUploadState::Uploading => "Uploading…",
            SessionUploadState::Uploaded => "Uploaded",
            SessionUploadState::Checking => "Checking…",
            SessionUploadState::Paused => "Paused",
            SessionUploadState::Blocked => "Waiting to retry",
            SessionUploadState::Stopped => "Upload stopped",
            SessionUploadState::Refused => "Refused by server",
            SessionUploadState::Unknown => "Status unavailable",
        }
    }

    /// Short icon label; pipeline milestones must not become fake percentages.
    pub fn icon_title(self) -> &'static str {
        if self == Self::Local {
            "Local only"
        } else {
            self.title()
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            SessionUploadState::Discovering => "Session discovered. Preparing it for upload selection.",
            SessionUploadState::Local => "Not selected for upload. This does not remove any copy uploaded previously.",
            SessionUploadState::Preparing => "Enabled for upload. Delivery has not been confirmed yet.",
            SessionUploadState::Waiting => "Your organization uploads this session once it has been quiet for the upload window. Until then you can choose Don't upload.",
            SessionUploadState::Queued => "Waiting for the uploader to send this session.",
            SessionUploadState::Uploading => "The uploader is sending a batch containing this session.",
            SessionUploadState::Uploaded => "The uploader reports this session is up to date.",
            SessionUploadState::Checking => "Enabled for upload. Agent Relay is still confirming whether this session is up to date.",
            SessionUploadState::Paused => "Enabled for upload. Resume uploads to continue.",
            SessionUploadState::Blocked => "Enabled for upload, but the uploader is stopped or retrying a problem. See the upload status in the header.",
            SessionUploadState::Stopped => "Enabled for upload, but a problem stopped uploads. Queued records are preserved; retry uploads from the upload status in the header.",
            SessionUploadState::Refused => "Enabled for upload, but the server refused this session. Its records are kept and retried automatically; other sessions keep uploading.",
            SessionUploadState::Unknown => "Enabled for upload, but delivery status is not available yet.",
        }
    }

    /// The detail with what the status adds: while the receiver refuses
    /// everything, a refused row says nothing new is sent, as the stage
    /// does. The Mac's `detail(gate:)`.
    pub fn detail_for(self, status: Option<&StatusView>) -> &'static str {
        if self == SessionUploadState::Refused && status.is_some_and(|status| status.refusing_all) {
            "Enabled for upload, but the server refused this session. Its records are kept and retried automatically; nothing new is sent until the server accepts one."
        } else {
            self.detail()
        }
    }

    /// The status pill's glyph, named for the Mac's SF Symbol.
    pub fn symbol(self) -> &'static str {
        match self {
            SessionUploadState::Discovering | SessionUploadState::Preparing => "clock",
            SessionUploadState::Waiting => "hourglass",
            SessionUploadState::Local => "desktopcomputer",
            SessionUploadState::Queued => "tray.and.arrow.up",
            SessionUploadState::Uploading => "arrow.up.circle.fill",
            SessionUploadState::Uploaded => "checkmark.circle.fill",
            SessionUploadState::Checking => "arrow.triangle.2.circlepath",
            SessionUploadState::Paused => "pause.circle",
            SessionUploadState::Blocked
            | SessionUploadState::Stopped
            | SessionUploadState::Refused => "exclamationmark.circle",
            SessionUploadState::Unknown => "questionmark.circle",
        }
    }

    /// How far along the upload pipeline the session is; `None` outside it.
    pub fn pipeline_progress(self) -> Option<f64> {
        match self {
            SessionUploadState::Preparing => Some(0.25),
            SessionUploadState::Queued => Some(0.5),
            SessionUploadState::Uploading => Some(0.75),
            SessionUploadState::Uploaded => Some(1.0),
            SessionUploadState::Discovering
            | SessionUploadState::Local
            | SessionUploadState::Waiting
            | SessionUploadState::Checking
            | SessionUploadState::Paused
            | SessionUploadState::Blocked
            | SessionUploadState::Stopped
            | SessionUploadState::Refused
            | SessionUploadState::Unknown => None,
        }
    }

    /// Waiting to upload; not yet confirmed is not waiting.
    pub fn is_pending(self) -> bool {
        !matches!(
            self,
            SessionUploadState::Discovering
                | SessionUploadState::Local
                | SessionUploadState::Uploaded
                | SessionUploadState::Checking
        )
    }
}

/// When a waiting session uploads, as its row and detail show it: "Uploads in
/// N min", rounded up and never under one minute. As on the Mac.
pub fn uploads_in(until_ms: i64, now_ms: i64) -> String {
    let minutes = ((until_ms - now_ms).max(0) + 59_999) / 60_000;
    format!("Uploads in {} min", minutes.max(1))
}

/// The row's short upload label: [`uploads_in`] for a waiting session whose
/// window end is known, else the state's own label.
pub fn upload_label(state: SessionUploadState, session: &UploadSession, now_ms: i64) -> String {
    match (state, session.upload_hold_until_ms) {
        (SessionUploadState::Waiting, Some(until)) => uploads_in(until, now_ms),
        _ => state.icon_title().to_string(),
    }
}

/// The row's label with what it cannot show alone: a refused session names
/// the server's reason, "Refused by server (receiver rejected)". As on the Mac.
pub fn session_upload_label(
    state: SessionUploadState,
    session: &UploadSession,
    status: Option<&StatusView>,
    now_ms: i64,
) -> String {
    let reason = status.and_then(|status| super::refused_reason(session, &status.refused_sessions));
    match (state, reason) {
        (SessionUploadState::Refused, Some(reason)) => format!("{} ({reason})", state.title()),
        _ => upload_label(state, session, now_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{row, view};
    use super::super::UploadSummary;
    use super::*;
    use crate::contract::account::Stage;
    use serde_json::json;

    /// A refused session's own row says the server refused it and why, and
    /// does not hold the summary at waiting for confirmation. As on the Mac.
    #[test]
    fn a_refused_session_row_reads_refused_with_the_reason() {
        let status = view(
            json!({"delivery": {"refused_sessions": [{"source": "claude",
            "session_id": "a", "reason": "receiver_rejected", "records": 4,
            "next_attempt_ms": 0}]}}),
        );
        let refused = row(
            json!({"source": "claude", "session_id": "a", "included": true,
            "status": "queued"}),
        );
        let other = row(
            json!({"source": "codex", "session_id": "a", "included": true,
            "status": "uploaded"}),
        );
        let state = SessionUploadState::of(&refused, Some(&status));
        assert_eq!(state, SessionUploadState::Refused);
        assert!(state
            .detail_for(Some(&status))
            .ends_with("other sessions keep uploading."));
        let refusing_all = view(
            json!({"delivery": {"refusing_all": "receiver_rejected", "refused_sessions": [{"source": "claude",
            "session_id": "a", "reason": "receiver_rejected", "records": 4,
            "next_attempt_ms": 0}]}}),
        );
        assert!(state
            .detail_for(Some(&refusing_all))
            .ends_with("nothing new is sent until the server accepts one."));
        assert_eq!(state.title(), "Refused by server");
        assert_eq!(state.symbol(), "exclamationmark.circle");
        assert_eq!(state.pipeline_progress(), None);
        assert!(state.is_pending());
        assert_eq!(
            session_upload_label(state, &refused, Some(&status), 0),
            "Refused by server (receiver rejected)"
        );
        assert_eq!(
            SessionUploadState::of(&other, Some(&status)),
            SessionUploadState::Uploaded
        );
        let summary = UploadSummary::new(&status, &[refused.clone(), other], 0);
        assert_ne!(summary.headline, "Waiting for upload confirmation");
        assert_eq!(summary.stage, Stage::UpToDate);
        // Without the refusal the same row waits for confirmation.
        let plain = view(json!({}));
        assert_eq!(
            SessionUploadState::of(&refused, Some(&plain)),
            SessionUploadState::Queued
        );
        assert_eq!(
            UploadSummary::new(&plain, &[refused], 0).headline,
            "Waiting for upload confirmation"
        );
    }
}
