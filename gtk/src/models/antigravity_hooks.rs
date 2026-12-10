//! The Antigravity provider page's Messages wording: Agent Relay's hooks in
//! `~/.gemini/config/hooks.json`, which the core has on macOS, Linux (x64)
//! and Windows. Before Antigravity has run here, or where the core has no
//! hooks, the page shows `ANTIGRAVITY_HOOKS_UNAVAILABLE` instead of its
//! Turn On/Off row. The Mac's `AntigravityHooks` is the reference, word for
//! word.

pub const ANTIGRAVITY_HOOKS_TITLE: &str = "Antigravity conversations";
pub const ANTIGRAVITY_HOOKS_ON_DETAIL: &str = "Agent Relay's hooks deliver messages, and its sidecar wakes open Antigravity App 2.39+ chats after they finish a turn. CLI and standalone IDE chats receive messages at their next step. Relay MCP setup is shown in Connection details. In a new Antigravity chat, say ‘go on the relay’ to join; open Sessions, select that chat, then choose Details to check Receive messages.";
pub const ANTIGRAVITY_HOOKS_OFF_DETAIL: &str = "Without Agent Relay's hooks, messages for an Antigravity conversation wait in its inbox, unheard. Turn this on to add the hooks and the App's idle-wake sidecar; open App 2.39+ chats then wake for new messages.";
pub const ANTIGRAVITY_HOOKS_UNAVAILABLE: &str = "Open Antigravity once on this computer, then return here to connect its messages. Messaging Antigravity conversations is available on macOS, Linux (x64) and Windows; Antigravity sessions are listed and uploaded everywhere.";
pub const ANTIGRAVITY_HOOKS_TURN_ON_HELP: &str = "Add Agent Relay's hooks and wake sidecar to Antigravity";
pub const ANTIGRAVITY_HOOKS_TURN_OFF_HELP: &str = "Remove Agent Relay's hooks and wake sidecar from Antigravity";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_hooks_wording_matches_the_mac() {
        let mac = include_str!("../../../macos/Sources/RelayDesktopCore/AntigravityHooks.swift");
        for (name, text) in [
            ("title", ANTIGRAVITY_HOOKS_TITLE),
            ("onExplanation", ANTIGRAVITY_HOOKS_ON_DETAIL),
            ("offExplanation", ANTIGRAVITY_HOOKS_OFF_DETAIL),
            ("unavailable", ANTIGRAVITY_HOOKS_UNAVAILABLE),
            ("turnOnHelp", ANTIGRAVITY_HOOKS_TURN_ON_HELP),
            ("turnOffHelp", ANTIGRAVITY_HOOKS_TURN_OFF_HELP),
        ] {
            let line = format!("public static let {name} = \"{text}\"");
            assert!(mac.contains(&line), "{name} differs from the Mac's");
        }
    }
}
