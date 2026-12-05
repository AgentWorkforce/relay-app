//! The Antigravity provider page's Messages wording: Agent Relay's hooks in
//! `~/.gemini/config/hooks.json`, which the core has only on macOS, so Linux
//! and Windows show `ANTIGRAVITY_HOOKS_UNAVAILABLE` where the Mac has its
//! Turn On/Off row. The Mac's `AntigravityHooks` is the reference, word for
//! word.

pub const ANTIGRAVITY_HOOKS_TITLE: &str = "Antigravity conversations";
pub const ANTIGRAVITY_HOOKS_ON_DETAIL: &str = "Agent Relay's hooks are in ~/.gemini/config/hooks.json. An Antigravity conversation gets its messages at its next step or when its turn ends.";
pub const ANTIGRAVITY_HOOKS_OFF_DETAIL: &str = "Without Agent Relay's hooks, messages for an Antigravity conversation wait in its inbox, unheard. Turn this on to add them to ~/.gemini/config/hooks.json, so an Antigravity conversation gets its messages at its next step or when its turn ends.";
pub const ANTIGRAVITY_HOOKS_UNAVAILABLE: &str = "Messaging Antigravity conversations is available only on macOS, once Antigravity has run on this computer. Antigravity sessions are still listed and uploaded.";
pub const ANTIGRAVITY_HOOKS_TURN_ON_HELP: &str = "Add Agent Relay's hooks to Antigravity";
pub const ANTIGRAVITY_HOOKS_TURN_OFF_HELP: &str = "Remove Agent Relay's hooks from Antigravity";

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
