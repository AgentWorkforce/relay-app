//! Session details preferences and edit identity; no widget or core calls.
pub const SESSION_DETAILS_WIDTH_KEY: &str = "agent-relay.desktop.details-width";
pub const SESSION_DETAILS_OPEN_KEY: &str = "agent-relay.desktop.details-open";
pub const SESSION_DETAILS_DEFAULT: i32 = 320;
pub const SESSION_DETAILS_MIN: i32 = 260;
pub const SESSION_DETAILS_MAX: i32 = 480;

pub fn restored_details_width(value: Option<i64>) -> i32 {
    value
        .filter(|n| (260..=480).contains(n))
        .map_or(320, |n| n as i32)
}

pub fn resized_details_width(value: i32) -> i32 {
    value.clamp(SESSION_DETAILS_MIN, SESSION_DETAILS_MAX)
}

pub fn keyboard_details_width(value: i32, right: bool, large_step: bool) -> i32 {
    resized_details_width(
        value.saturating_add((if right { 1 } else { -1 }) * if large_step { 48 } else { 16 }),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionAgentNameEdit {
    pub session_key: String,
    pub agent_name: String,
    pub original: String,
}

impl SessionAgentNameEdit {
    pub fn requested_name(
        &self,
        session_key: &str,
        agent_name: &str,
        draft: &str,
        busy: bool,
    ) -> Option<String> {
        let requested = draft.trim().trim_matches('@').to_lowercase();
        (!busy
            && self.session_key == session_key
            && self.agent_name == agent_name
            && !requested.is_empty()
            && requested != self.original)
            .then_some(requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_corruption_and_extreme_drags_cannot_hide_the_transcript() {
        for invalid in [None, Some(i64::MIN), Some(259), Some(481), Some(i64::MAX)] {
            assert_eq!(restored_details_width(invalid), 320);
        }
        assert_eq!(restored_details_width(Some(415)), 415);
        assert_eq!(resized_details_width(i32::MIN), 260);
        assert_eq!(resized_details_width(i32::MAX), 480);
        assert_eq!(keyboard_details_width(320, true, false), 336);
        assert_eq!(keyboard_details_width(320, false, true), 272);
        assert_eq!(keyboard_details_width(270, false, true), 260);
        assert_eq!(keyboard_details_width(470, true, true), 480);
    }
    #[test]
    fn blur_cannot_rename_a_later_session_or_a_replaced_agent() {
        let edit = SessionAgentNameEdit {
            session_key: "codex:a".into(),
            agent_name: "worker".into(),
            original: "worker".into(),
        };
        assert_eq!(
            edit.requested_name("codex:a", "worker", " @Review ", false)
                .as_deref(),
            Some("review")
        );
        assert!(edit
            .requested_name("codex:b", "worker", "review", false)
            .is_none());
        assert!(edit
            .requested_name("codex:a", "replacement", "review", false)
            .is_none());
        assert!(edit
            .requested_name("codex:a", "worker", "review", true)
            .is_none());
        assert!(edit
            .requested_name("codex:a", "worker", "worker", false)
            .is_none());
    }
}
