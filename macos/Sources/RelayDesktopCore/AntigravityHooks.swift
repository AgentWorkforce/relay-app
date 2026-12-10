import Foundation

/// The `antigravity_direct_delivery` setting's wording on the Antigravity
/// provider page, shared with Linux and Windows
/// (`agent_relay_app::models::ANTIGRAVITY_HOOKS_*`). Agent Relay's hooks in
/// `~/.gemini/config/hooks.json` hand an Antigravity conversation its
/// messages at its next step or when its turn ends. Adding Antigravity as a
/// provider turns them on. The core has them on macOS, Linux (x64) and
/// Windows (`antigravity::proof::SUPPORTED`).
public enum AntigravityHooks {
    public static let title = "Antigravity conversations"
    public static let onExplanation = "Agent Relay's hooks deliver messages, and its sidecar wakes open Antigravity App 2.39+ chats after they finish a turn. CLI and standalone IDE chats receive messages at their next step. Relay MCP setup is shown in Connection details. In a new Antigravity chat, say ‘go on the relay’ to join; open Sessions, select that chat, then choose Details to check Receive messages."
    public static let offExplanation = "Without Agent Relay's hooks, messages for an Antigravity conversation wait in its inbox, unheard. Turn this on to add the hooks and the App's idle-wake sidecar; open App 2.39+ chats then wake for new messages."
    /// Shown when the core reports no hooks setting: before Antigravity has
    /// run here, or where the core has no hooks (Linux on arm64).
    public static let unavailable = "Open Antigravity once on this computer, then return here to connect its messages. Messaging Antigravity conversations is available on macOS, Linux (x64) and Windows; Antigravity sessions are listed and uploaded everywhere."
    public static let turnOnHelp = "Add Agent Relay's hooks and wake sidecar to Antigravity"
    public static let turnOffHelp = "Remove Agent Relay's hooks and wake sidecar from Antigravity"
}
