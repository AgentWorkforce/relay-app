use agent_relay_desktop_core::contract::account::{ClaudeCloudHealth, ClaudeCloudHealthState};
use agent_relay_node::relay::contract::agents::SettingsChange;

pub const CLAUDE_CHAT_ACCESS_TITLE: &str = "Find your chats";
pub const CLAUDE_CHAT_ACCESS_ALLOW: &str = "Allow chat access";
pub const CLAUDE_CHAT_ACCESS_DETAIL: &str = "Allow Agent Relay to find your Claude chats and share their history according to your existing sharing choices.";
pub const CLAUDE_CHAT_ACCESS_DISCOVERY: &str = "Chats appear after access, any required sign-in and the first successful scan. Your existing history-sharing choices stay in effect. Turn on Receive messages for each chat you want on Relay.";
pub const CLAUDE_CHAT_ACCESS_SIGN_IN: &str = "Sign in to Claude";
pub const CLAUDE_CHAT_ACCESS_SIGN_IN_HELP: &str =
    "Opens Claude’s sign-in. Use the same account as Claude Desktop, then return here.";
pub const CLAUDE_CHAT_ACCESS_SHARING: &str = "Sharing preferences";
pub const CLAUDE_CHAT_ACCESS_CHECK: &str = "Check Claude access";

#[derive(Debug, PartialEq, Eq)]
pub struct ClaudeChatAccessPresentation {
    pub status: &'static str,
    pub detail: &'static str,
    pub offers_sign_in: bool,
}

pub fn claude_chat_access_presentation(
    allowed: bool,
    health: Option<&ClaudeCloudHealth>,
) -> ClaudeChatAccessPresentation {
    let (status, detail, offers_sign_in) = if !allowed {
        (
            "Chat access is off",
            "Allow access to start finding your chats.",
            false,
        )
    } else if health.is_some_and(|health| health.claude_code_sign_in) {
        (
            "Sign-in needed",
            "Sign in to the Claude account you use in Claude Desktop, then return here.",
            true,
        )
    } else {
        match health.map(|health| health.state) {
            Some(ClaudeCloudHealthState::Working) => (
                "Chat discovery is working",
                "Open Sessions to find your chats. New changes appear after a successful scan.",
                false,
            ),
            Some(ClaudeCloudHealthState::Blocked | ClaudeCloudHealthState::NeedsAttention) => (
                "Chat access needs attention",
                "Review your sharing and access permissions, then try again.",
                false,
            ),
            Some(ClaudeCloudHealthState::Checking) | None => (
                "Finding your chats",
                "Waiting for the first successful scan. Claude may ask you to allow access.",
                false,
            ),
        }
    };
    ClaudeChatAccessPresentation {
        status,
        detail,
        offers_sign_in,
    }
}

/// The existing opt-in only; provider, history and relay choices are untouched.
pub fn claude_chat_access_change(allowed: bool) -> SettingsChange {
    SettingsChange {
        claude_cloud_sessions: Some(allowed),
        ..SettingsChange::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(value: serde_json::Value) -> ClaudeCloudHealth {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_fresh_user_sees_consent_before_sign_in_or_discovery() {
        let needs_login =
            health(serde_json::json!({"state":"needs_attention", "claude_code_sign_in":true}));
        let shown = claude_chat_access_presentation(false, Some(&needs_login));
        assert_eq!(shown.status, "Chat access is off");
        assert!(!shown.offers_sign_in);
        assert_eq!(
            claude_chat_access_presentation(true, Some(&needs_login)).status,
            "Sign-in needed"
        );
        assert!(claude_chat_access_presentation(true, Some(&needs_login)).offers_sign_in);
    }

    #[test]
    fn helper_setup_does_not_claim_discovery_or_access_is_ready() {
        assert_eq!(
            claude_chat_access_presentation(true, None).status,
            "Finding your chats"
        );
        let blocked = health(serde_json::json!({"state":"blocked"}));
        assert_eq!(
            claude_chat_access_presentation(true, Some(&blocked)).status,
            "Chat access needs attention"
        );
        let working = health(serde_json::json!({"state":"working"}));
        assert_eq!(
            claude_chat_access_presentation(true, Some(&working)).status,
            "Chat discovery is working"
        );
        assert!(CLAUDE_CHAT_ACCESS_DISCOVERY.contains("existing history-sharing choices"));
        assert!(CLAUDE_CHAT_ACCESS_DISCOVERY.contains("Turn on Receive messages"));
    }

    #[test]
    fn explicit_consent_changes_no_other_sharing_or_relay_choice() {
        for allowed in [false, true] {
            assert_eq!(
                serde_json::to_value(claude_chat_access_change(allowed)).unwrap(),
                serde_json::json!({"claude_cloud_sessions":allowed})
            );
        }
    }
}
