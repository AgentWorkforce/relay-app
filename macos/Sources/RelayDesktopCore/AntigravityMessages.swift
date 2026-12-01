import Foundation

/// The macOS-only connection for incoming Antigravity messages. The core
/// reports no value on unsupported platforms or before Antigravity has run;
/// `false` is an explicit offer, never permission to install hooks silently.
public enum AntigravityMessages {
    public static let settingKey = "antigravity_direct_delivery"
    public static let title = "Antigravity incoming messages"
    public static let connectedDetail = "Connected. Incoming messages reach open Antigravity conversations at the next invocation or when the turn ends. Disconnect removes only Agent Relay's managed hooks."
    public static let disconnectedDetail = "Connect to add Agent Relay's managed hooks to ~/.gemini/config/hooks.json so open Antigravity conversations can receive incoming messages."
    public static let connectAction = "Connect"
    public static let disconnectAction = "Disconnect"
    public static let connectHelp = "Connect incoming Antigravity messages"
    public static let disconnectHelp = "Disconnect incoming Antigravity messages"

    /// The setting is absent unless this core supports Antigravity hooks and
    /// Antigravity has run on the computer.
    public static func shows(setting: Bool?) -> Bool {
        setting != nil
    }
}
