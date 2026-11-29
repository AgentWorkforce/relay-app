//! The choice to have Claude Code renew its own expired sign-in, as the Mac's
//! `ClaudeCloudHealthCopy` words it.
use agent_relay_desktop_core::contract::account::ClaudeCloudHealth;

/// The choice to have Claude Code renew its own expired sign-in
/// (`claude_cloud.renewal.set`).
pub const CLAUDE_RENEWAL_TITLE: &str = "Renew Claude Code's sign-in";
pub const CLAUDE_RENEWAL_DETAIL: &str = "When Claude Code's sign-in has expired, Agent Relay asks Claude Code to send a small message using your Claude plan, which renews it. Nothing is sent before it expires.";
/// Said after the detail where this cannot be done: everywhere but macOS,
/// the only system where a Claude Code can be verified as Anthropic's.
pub const CLAUDE_RENEWAL_UNAVAILABLE: &str = "Not available on this computer.";

/// The choice and whether this computer can act on it; `None` before a
/// listing or with an older core, when no row is drawn.
pub fn claude_renewal(health: Option<&ClaudeCloudHealth>) -> Option<(bool, bool)> {
    let health = health?;
    let supported = health.sign_in_renewal_supported;
    Some((health.sign_in_renewal? && supported, supported))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_renewal_choice_is_shown_as_the_core_reports_it() {
        let renewal = |fields: serde_json::Value| {
            claude_renewal(serde_json::from_value(fields).ok().as_ref())
        };
        use serde_json::json;
        assert_eq!(renewal(json!({"state": "working"})), None);
        assert_eq!(
            renewal(json!({"state": "working", "sign_in_renewal": true, "sign_in_renewal_supported": true})),
            Some((true, true))
        );
        assert_eq!(
            renewal(json!({"state": "working", "sign_in_renewal": true})),
            Some((false, false))
        );
    }
}
