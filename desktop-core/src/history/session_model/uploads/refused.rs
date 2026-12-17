//! Sessions the receiver refused, in words: which ones, and why, while the
//! other sessions keep uploading.

use crate::contract::account::RefusedUploadSession;

/// Sessions named before the rest are counted.
const NAMED: usize = 3;

/// The sentence naming the refused sessions and the receiver's reasons, or
/// `None` when there are none. While the receiver is `refusing_all`, no
/// other session uploads either until it accepts one.
pub fn refused_sessions_detail(
    sessions: &[RefusedUploadSession],
    refusing_all: bool,
) -> Option<String> {
    let first = sessions.first()?;
    let mut reasons: Vec<String> = Vec::new();
    for session in sessions {
        let reason = session.reason.replace('_', " ");
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
    let reasons = reasons.join(", ");
    let keep = if refusing_all {
        "retried automatically; nothing new is sent until the server accepts one."
    } else {
        "retried automatically; other sessions keep uploading."
    };
    if sessions.len() == 1 {
        let label = label(first);
        return Some(format!(
            "The server refused uploads from {label} ({reasons}). Its records are kept and {keep}"
        ));
    }
    let mut labels = sessions
        .iter()
        .take(NAMED)
        .map(label)
        .collect::<Vec<_>>()
        .join(", ");
    if sessions.len() > NAMED {
        labels = format!("{labels} and {} more", sessions.len() - NAMED);
    }
    Some(format!(
        "The server refused uploads from {} sessions: {labels} ({reasons}). Their records are kept and {keep}",
        sessions.len()
    ))
}

/// `source` and the first eight characters of the session id.
fn label(session: &RefusedUploadSession) -> String {
    let id = session.session_id.chars().take(8).collect::<String>();
    if id.is_empty() {
        session.source.clone()
    } else {
        format!("{} {id}", session.source)
    }
}

/// `detail` with the refused sessions' sentence after it, while uploads are
/// up to date or uploading; any other stage says what matters more.
pub fn with_refused(
    stage: crate::contract::account::Stage,
    detail: Option<String>,
    sessions: &[RefusedUploadSession],
    refusing_all: bool,
) -> Option<String> {
    use crate::contract::account::Stage;
    let refused = match stage {
        Stage::UpToDate | Stage::Uploading => refused_sessions_detail(sessions, refusing_all),
        _ => None,
    };
    match (detail, refused) {
        (Some(detail), Some(refused)) => Some(then(&detail, &refused)),
        (detail, refused) => detail.or(refused),
    }
}

/// `detail` and then `sentence`, ending `detail` with a full stop first when
/// it has none. As on the Mac (`StatusViewModel.then`).
pub fn then(detail: &str, sentence: &str) -> String {
    if detail.ends_with(['.', '!', '?', '…']) {
        format!("{detail} {sentence}")
    } else {
        format!("{detail}. {sentence}")
    }
}

/// The reason the receiver gave for refusing `session`, in words, when the
/// status lists it among the refused sessions.
pub fn refused_reason(
    session: &crate::contract::account::UploadSession,
    sessions: &[RefusedUploadSession],
) -> Option<String> {
    sessions
        .iter()
        .find(|refused| {
            refused.source == session.source && refused.session_id == session.session_id
        })
        .map(|refused| refused.reason.replace('_', " "))
}

/// Records waiting to send, without those of the refused sessions, which
/// wait for their own retry.
pub fn sendable(pending: u64, sessions: &[RefusedUploadSession]) -> u64 {
    let refused: u64 = sessions.iter().map(|session| session.records).sum();
    pending.saturating_sub(refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::account::Stage;

    fn refused(source: &str, session_id: &str, reason: &str) -> RefusedUploadSession {
        RefusedUploadSession {
            source: source.into(),
            session_id: session_id.into(),
            reason: reason.into(),
            records: 4,
            next_attempt_ms: 0,
        }
    }

    #[test]
    fn one_refused_session_is_named_with_the_reason() {
        let sessions = [refused(
            "claude",
            "0123456789abcdef",
            "capture_policy_session_predates_policy",
        )];
        assert_eq!(
            refused_sessions_detail(&sessions, false).as_deref(),
            Some("The server refused uploads from claude 01234567 (capture policy session predates policy). Its records are kept and retried automatically; other sessions keep uploading.")
        );
        assert_eq!(refused_sessions_detail(&[], false), None);
    }

    #[test]
    fn several_refused_sessions_name_three_and_count_the_rest() {
        let sessions = [
            refused("claude", "aaaaaaaaaa", "receiver_rejected"),
            refused("codex", "bbbbbbbbbb", "invalid_json"),
            refused("claude", "cccccccccc", "receiver_rejected"),
            refused("claude", "dddddddddd", "receiver_rejected"),
            refused("cursor", "", "receiver_rejected"),
        ];
        assert_eq!(
            refused_sessions_detail(&sessions, false).as_deref(),
            Some("The server refused uploads from 5 sessions: claude aaaaaaaa, codex bbbbbbbb, claude cccccccc and 2 more (receiver rejected, invalid json). Their records are kept and retried automatically; other sessions keep uploading.")
        );
    }

    #[test]
    fn the_status_names_a_refused_session_and_stays_up_to_date() {
        let status = super::super::tests::status(serde_json::json!({"delivery": {
            "bootstrap_complete": true, "pending_records": 4,
            "refused_sessions": [{"source": "claude", "session_id": "0123456789abcdef",
                "reason": "capture_policy_session_predates_policy", "records": 4,
                "attempts": 2, "next_attempt_ms": 7}],
        }}));
        let view = super::super::StatusView::new(&status);
        assert_eq!(view.headline, "Up to date");
        assert!(!view.stopped);
        assert_eq!(
            view.detail.as_deref(),
            Some("Monitoring for new session activity. The server refused uploads from claude 01234567 (capture policy session predates policy). Its records are kept and retried automatically; other sessions keep uploading.")
        );
    }

    #[test]
    fn a_receiver_refusing_everything_reads_retrying_never_up_to_date() {
        let status = super::super::tests::status(serde_json::json!({
            "stage": "uploading",
            "stage_message": "The server is refusing every upload; retrying automatically. 2 queued.",
            "delivery": {
            "bootstrap_complete": true, "pending_records": 9, "refusing_all": "invalid_payload",
            "refused_sessions": [
                {"source": "claude", "session_id": "aaaaaaaaaa", "reason": "invalid_payload",
                    "records": 4, "attempts": 3, "next_attempt_ms": 7},
                {"source": "codex", "session_id": "bbbbbbbbbb", "reason": "invalid_payload",
                    "records": 3, "attempts": 1, "next_attempt_ms": 9}],
        }}));
        let view = super::super::StatusView::new(&status);
        assert_eq!(view.headline, "Uploading…");
        assert!(!view.stopped);
        assert!(!view.can_retry);
        assert_eq!(
            view.detail.as_deref(),
            Some("The server is refusing every upload; retrying automatically. 2 queued. The server refused uploads from 2 sessions: claude aaaaaaaa, codex bbbbbbbb (invalid payload). Their records are kept and retried automatically; nothing new is sent until the server accepts one.")
        );
    }

    #[test]
    fn the_sentence_follows_an_up_to_date_or_uploading_detail_only() {
        let sessions = [refused("claude", "s", "receiver_rejected")];
        let sentence = refused_sessions_detail(&sessions, false);
        assert_eq!(
            with_refused(Stage::UpToDate, None, &sessions, false),
            sentence
        );
        assert_eq!(
            with_refused(Stage::Uploading, Some("Busy.".into()), &sessions, false),
            sentence.map(|sentence| format!("Busy. {sentence}"))
        );
        assert_eq!(with_refused(Stage::Offline, None, &sessions, false), None);
        assert_eq!(with_refused(Stage::UpToDate, None, &[], false), None);
    }
}
