//! What a session list shows for a reading: the Status column's words and
//! whether `is:active` matches. The Linux and Windows app uses this; macOS
//! keeps the same rule in `RelayDesktopCore/SessionAttention.swift`
//! (`SessionStatus`), and the core's session query draws the same line in
//! `SessionQueryPresentation::activity_status`.
//!
//! The reading is the only input. `sessions.activity` reports every session
//! that has not ended, so a session without one has; a list judges nothing
//! from the session list or the relay's roster.

use super::{SessionActivities, SessionActivityState};
use agent_relay_node::relay::store::Target;
use std::collections::HashMap;

/// What a status reads before the core has been asked, and for a session
/// not read yet.
pub const UNREAD: &str = "—";

/// One session's reading, as a list keeps it: what a row draws and nothing
/// that changes without changing the row (its time, the captured facts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionReading {
    pub state: SessionActivityState,
    /// The tool it runs or what it waits for.
    pub detail: Option<String>,
    /// The harness's own archive flag, when it records one.
    pub archived: Option<bool>,
}

impl SessionReading {
    pub fn of(state: SessionActivityState) -> Self {
        SessionReading {
            state,
            detail: None,
            archived: None,
        }
    }
}

/// Every reading by its row's key. `row_key` names the row of a session the
/// core lists as running; a `history` entry is keyed `SOURCE:SESSION_ID`,
/// which is its row's key. A running session's own reading is its row's.
pub fn readings_by_row(
    activities: &SessionActivities,
    row_key: impl Fn(&Target) -> Option<String>,
) -> HashMap<String, SessionReading> {
    let detail = |detail: &Option<String>| {
        detail
            .as_deref()
            .map(str::trim)
            .filter(|detail| !detail.is_empty())
            .map(str::to_string)
    };
    let mut readings: HashMap<String, SessionReading> = activities
        .history
        .iter()
        .map(|reading| {
            (
                format!("{}:{}", reading.source, reading.session_id),
                SessionReading {
                    state: reading.state,
                    detail: detail(&reading.detail),
                    archived: reading.lifecycle.as_ref().and_then(|l| l.archived),
                },
            )
        })
        .collect();
    for reading in &activities.sessions {
        if let Some(key) = row_key(&reading.target) {
            readings.insert(
                key,
                SessionReading {
                    state: reading.state,
                    detail: detail(&reading.detail),
                    archived: reading.lifecycle.as_ref().and_then(|l| l.archived),
                },
            );
        }
    }
    readings
}

/// The Status column's words. `known` is whether the core's readings have
/// arrived: until they have, no reading is not an answer. `archived` is the
/// thread's archive flag, its harness's or Agent Relay's: a fact apart from
/// what the session does.
pub fn status_label(reading: Option<&SessionReading>, archived: bool, known: bool) -> String {
    use SessionActivityState::*;
    if archived {
        return "Archived".into();
    }
    if !known {
        return UNREAD.into();
    }
    match reading.map(|reading| (reading.state, reading.detail.as_deref())) {
        Some((WaitingForYou, _)) => "Waiting for you".into(),
        Some((Thinking, _)) => "Thinking".into(),
        Some((Tool, Some(tool))) => format!("Running {tool}"),
        Some((Tool, None)) => "Running a tool".into(),
        Some((Running, _)) => "Running".into(),
        Some((Idle, _)) => "Idle".into(),
        Some((Ended, _)) | None => "Finished".into(),
        Some((Unknown, _)) => UNREAD.into(),
    }
}

/// Whether `is:active` matches: a turn is under way or waits for the
/// person, or the session runs with no turn record.
pub fn is_active(reading: Option<&SessionReading>) -> bool {
    use SessionActivityState::*;
    matches!(
        reading.map(|reading| reading.state),
        Some(Thinking | Tool | WaitingForYou | Running)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_activity::Seen;
    use agent_relay_node::relay::store::SessionKind;

    #[test]
    fn the_status_is_the_reading_and_nothing_else() {
        use SessionActivityState::*;
        let reading = |state, detail: Option<&str>| SessionReading {
            state,
            detail: detail.map(str::to_string),
            archived: None,
        };
        let label = |state, detail| status_label(Some(&reading(state, detail)), false, true);
        assert_eq!(label(WaitingForYou, Some("approve Bash")), "Waiting for you");
        assert_eq!(label(Thinking, None), "Thinking");
        assert_eq!(label(Tool, Some("Bash")), "Running Bash");
        assert_eq!(label(Tool, None), "Running a tool");
        assert_eq!(label(Running, None), "Running");
        assert_eq!(label(Idle, None), "Idle");
        assert_eq!(label(Ended, None), "Finished");
        assert_eq!(label(Unknown, None), UNREAD);
        // The core reports every session that has not ended.
        assert_eq!(status_label(None, false, true), "Finished");
        // Until its readings arrive nothing is claimed.
        assert_eq!(status_label(None, false, false), UNREAD);
        // Archived is the thread's own fact, whatever the session does.
        assert_eq!(status_label(Some(&reading(Tool, None)), true, false), "Archived");

        let active = |state| is_active(Some(&reading(state, None)));
        assert!(active(Thinking) && active(Tool) && active(WaitingForYou) && active(Running));
        assert!(!active(Idle) && !active(Ended) && !active(Unknown) && !is_active(None));
        // The core's session query draws the same line.
        for state in [Thinking, Tool, WaitingForYou, Running, Idle, Ended, Unknown] {
            let presentation = crate::contract::account::SessionQueryPresentation {
                activity_states: Some([("k".to_string(), state)].into_iter().collect()),
                ..Default::default()
            };
            assert_eq!(presentation.activity_status("k") == Some("active"), active(state), "{state:?}");
        }
    }

    #[test]
    fn readings_are_keyed_by_row_and_a_running_sessions_own_wins() {
        use SessionActivityState::*;
        let codex = Target::new(SessionKind::Codex, "a");
        let grok = Target::new(SessionKind::Grok, "g");
        let mut archived = Seen::of(Idle, None);
        archived.lifecycle.archived = Some(true);
        let activities = SessionActivities {
            sessions: vec![
                Seen::of(Tool, Some(" exec ")).into_activity(codex.clone()),
                archived.into_activity(grok),
            ],
            history: vec![
                Seen::of(WaitingForYou, Some("plan approval")).into_history("antigravity", "conv".into()),
                Seen::of(Idle, None).into_history("codex", "a".into()),
            ],
        };
        let readings = readings_by_row(&activities, |target| (*target == codex).then(|| "codex:a".into()));
        assert_eq!(readings.len(), 2, "a running session with no row is not kept");
        assert_eq!(readings["codex:a"], SessionReading { state: Tool, detail: Some("exec".into()), archived: None });
        assert_eq!(readings["antigravity:conv"].detail.as_deref(), Some("plan approval"));
    }
}
