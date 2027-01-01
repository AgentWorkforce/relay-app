import Foundation

/// Presentation for the existing cloud-session consent, without changing it.
public enum ClaudeChatAccess {
    public static let title = "Find your chats"
    public static let allow = "Allow chat access"
    public static let consentDetail = "This shared switch finds and uploads Claude Desktop Chat and Claude Code cloud-session history using the Claude Code sign-in in ~/.claude while that folder is shared. Existing history-sharing choices apply. Turning it off stops cloud-session discovery and uploads for both."
    public static let permissionDetail = "On macOS, allow Agent Relay to use your Claude sign-in when asked."
    public static let discoveryDetail = "Chats appear after access, any required sign-in and the first successful scan. Your existing history-sharing choices stay in effect. Turn on Receive messages for each chat you want on Relay."
    public static let signIn = "Sign in to Claude"
    public static let signInHelp = "Opens Claude’s sign-in. Use the same account as Claude Desktop, then return here."
    public static let sharing = "Sharing preferences"
    public static let check = "Check Claude access"

    public enum Tone: Equatable { case neutral, working, attention }

    public struct Presentation: Equatable {
        public let status: String
        public let detail: String
        public let offersSignIn: Bool
        public let tone: Tone
    }

    public static func presentation(allowed: Bool, health: ClaudeCloudHealth?) -> Presentation {
        if !allowed {
            return Presentation(status: "Chat access is off", detail: "Allow access to start finding your chats.", offersSignIn: false, tone: .neutral)
        }
        if ClaudeCloudHealthCopy.offersSignIn(health) {
            return Presentation(status: "Sign-in needed", detail: "Sign in to the Claude account you use in Claude Desktop, then return here.", offersSignIn: true, tone: .attention)
        }
        switch health?.state {
        case .working?:
            return Presentation(status: "Chat discovery is working", detail: "Open Sessions to find your chats. New changes appear after a successful scan.", offersSignIn: false, tone: .working)
        case .blocked?, .needsAttention?:
            return Presentation(status: "Chat access needs attention", detail: blockedDetail(health), offersSignIn: false, tone: .attention)
        case .checking?, nil:
            return Presentation(status: "Finding your chats", detail: "Waiting for the first successful scan. Claude may ask you to allow access.", offersSignIn: false, tone: .neutral)
        }
    }

    private static func blockedDetail(_ health: ClaudeCloudHealth?) -> String {
        var reason = health?.reason?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if reason.isEmpty { reason = "Review your sharing and access permissions, then try again." }
        if health?.keychainErrorCode != nil || reason.range(of: "keychain", options: .caseInsensitive) != nil {
            if let legacy = reason.range(of: "turn claude cloud sessions off and on", options: .caseInsensitive) {
                reason = String(reason[..<legacy.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
            }
            return reason + " Choose Check Claude access to request permission again."
        }
        return reason
    }

    /// The existing opt-in only; provider, history and relay choices are untouched.
    public static func change(allowed: Bool) -> SettingsChange {
        SettingsChange(claudeCloudSessions: allowed)
    }
}
