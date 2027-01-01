use agent_relay_desktop_core::contract::account::{ClaudeCloudHealth, ClaudeCloudHealthState};
use agent_relay_node::relay::contract::agents::SettingsChange;

pub const CLAUDE_CHAT_ACCESS_TITLE: &str = "Find your chats";
pub const CLAUDE_CHAT_ACCESS_ALLOW: &str = "Allow chat access";
pub const CLAUDE_CHAT_ACCESS_DETAIL: &str = "This shared switch finds and uploads Claude Desktop Chat and Claude Code cloud-session history using the Claude Code sign-in in ~/.claude while that folder is shared. Existing history-sharing choices apply. Turning it off stops cloud-session discovery and uploads for both.";
pub const CLAUDE_CHAT_ACCESS_DISCOVERY: &str = "Chats appear after access, any required sign-in and the first successful scan. Your existing history-sharing choices stay in effect. Turn on Receive messages for each chat you want on Relay.";
pub const CLAUDE_CHAT_ACCESS_SIGN_IN: &str = "Sign in to Claude";
pub const CLAUDE_CHAT_ACCESS_SIGN_IN_HELP: &str =
    "Opens Claude’s sign-in. Use the same account as Claude Desktop, then return here.";
pub const CLAUDE_CHAT_ACCESS_SHARING: &str = "Sharing preferences";
pub const CLAUDE_CHAT_ACCESS_CHECK: &str = "Check Claude access";

#[derive(Debug, PartialEq, Eq)]
pub enum ClaudeChatAccessTone {
    Neutral,
    Working,
    Attention,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClaudeChatAccessPresentation {
    pub status: &'static str,
    pub detail: String,
    pub offers_sign_in: bool,
    pub tone: ClaudeChatAccessTone,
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
            Some(ClaudeCloudHealthState::Blocked | ClaudeCloudHealthState::NeedsAttention) => {
                return ClaudeChatAccessPresentation {
                    status: "Chat access needs attention",
                    detail: blocked_detail(health),
                    offers_sign_in: false,
                    tone: ClaudeChatAccessTone::Attention,
                };
            }
            Some(ClaudeCloudHealthState::Checking) | None => (
                "Finding your chats",
                "Waiting for the first successful scan. Claude may ask you to allow access.",
                false,
            ),
        }
    };
    let tone = if !allowed {
        ClaudeChatAccessTone::Neutral
    } else if offers_sign_in {
        ClaudeChatAccessTone::Attention
    } else if health.is_some_and(|health| health.state == ClaudeCloudHealthState::Working) {
        ClaudeChatAccessTone::Working
    } else {
        ClaudeChatAccessTone::Neutral
    };
    ClaudeChatAccessPresentation {
        status,
        detail: detail.into(),
        offers_sign_in,
        tone,
    }
}

fn blocked_detail(health: Option<&ClaudeCloudHealth>) -> String {
    let mut reason = health
        .and_then(|health| health.reason.as_deref())
        .unwrap_or("")
        .trim()
        .to_owned();
    if reason.is_empty() {
        reason = "Review your sharing and access permissions, then try again.".into();
    }
    if cfg!(target_os = "macos")
        && (health.is_some_and(|health| health.keychain_error_code.is_some())
            || reason.to_ascii_lowercase().contains("keychain"))
    {
        if let Some(legacy) = reason
            .to_ascii_lowercase()
            .find("turn claude cloud sessions off and on")
        {
            reason.truncate(legacy);
            reason = reason.trim().to_owned();
        }
        reason.push_str(" Choose Check Claude access to request permission again.");
    }
    reason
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
    fn sign_in_attention_overrides_a_previous_successful_scan() {
        let previous = health(serde_json::json!({"state":"working", "claude_code_sign_in":true}));
        let shown = claude_chat_access_presentation(true, Some(&previous));
        assert_eq!(shown.status, "Sign-in needed");
        assert_eq!(shown.tone, ClaudeChatAccessTone::Attention);
        assert_eq!(
            claude_chat_access_presentation(false, Some(&previous)).tone,
            ClaudeChatAccessTone::Neutral
        );
        let working = health(serde_json::json!({"state":"working"}));
        assert_eq!(
            claude_chat_access_presentation(true, Some(&working)).tone,
            ClaudeChatAccessTone::Working
        );
        let blocked = health(serde_json::json!({"state":"blocked"}));
        assert_eq!(
            claude_chat_access_presentation(true, Some(&blocked)).tone,
            ClaudeChatAccessTone::Attention
        );
        assert_eq!(
            claude_chat_access_presentation(true, None).tone,
            ClaudeChatAccessTone::Neutral
        );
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
    fn unavailable_sign_in_keeps_its_reason_only_after_consent() {
        let unavailable = health(
            serde_json::json!({"state":"needs_attention", "reason":"Finish setup in Claude Desktop before signing in.", "claude_code_sign_in":false}),
        );
        assert_eq!(
            claude_chat_access_presentation(true, Some(&unavailable)).detail,
            "Finish setup in Claude Desktop before signing in."
        );
        assert!(!claude_chat_access_presentation(false, Some(&unavailable))
            .detail
            .contains("Finish setup"));
        let offered = health(
            serde_json::json!({"state":"blocked", "reason":"Technical detail", "claude_code_sign_in":true}),
        );
        assert!(!claude_chat_access_presentation(true, Some(&offered))
            .detail
            .contains("Technical detail"));
        let keychain = health(
            serde_json::json!({"state":"blocked", "keychain_error_code":-25337, "reason":"Keychain access was denied. Turn Claude cloud sessions off and on again in Settings."}),
        );
        let shown = claude_chat_access_presentation(true, Some(&keychain)).detail;
        assert!(shown.contains("Keychain access was denied"));
        if cfg!(target_os = "macos") {
            assert!(shown.contains("Check Claude access"));
            assert!(!shown.contains("off and on"));
        }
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
