import Foundation

/// The `antigravity_direct_delivery` setting's wording on the Antigravity
/// provider page, shared with Linux and Windows
/// (`agent_relay_app::models::ANTIGRAVITY_HOOKS_*`). Agent Relay's hooks in
/// `~/.gemini/config/hooks.json` hand an Antigravity conversation its
/// messages at its next step or when its turn ends. Adding Antigravity as a
/// provider turns them on; the core has them only on macOS.
public enum AntigravityHooks {
    public static let title = "Antigravity conversations"
    public static let onExplanation = "Agent Relay's hooks are in ~/.gemini/config/hooks.json. An Antigravity conversation gets its messages at its next step or when its turn ends."
    public static let offExplanation = "Without Agent Relay's hooks, messages for an Antigravity conversation wait in its inbox, unheard. Turn this on to add them to ~/.gemini/config/hooks.json, so an Antigravity conversation gets its messages at its next step or when its turn ends."
    /// Shown when the core reports no hooks setting: on Linux and Windows,
    /// or before Antigravity has run here.
    public static let unavailable = "Messaging Antigravity conversations is available only on macOS, once Antigravity has run on this computer. Antigravity sessions are still listed and uploaded."
    public static let turnOnHelp = "Add Agent Relay's hooks to Antigravity"
    public static let turnOffHelp = "Remove Agent Relay's hooks from Antigravity"
}
