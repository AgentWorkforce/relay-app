import Foundation

/// The Agent Relay plugin a person adds to their own Claude account for
/// Claude Chat. Claude saves Chat plugins to the claude.ai account, not this
/// computer, and documents no API, file or link that adds one for an
/// individual, so the person adds it and selects Connect. Agent Relay cannot
/// read whether it was added. Mirrors the core's `mcp_settings::claude_plugin`
/// word for word; GTK uses the core's copy.
public struct ClaudeChatPlugin: Equatable, Sendable {
    /// The package name in the marketplace.
    public let name: String
    /// The name Claude's Plugins page shows.
    public let displayName: String
    /// The Agent Relay site its Connect signs in to, in the person's words.
    public let destination: String
    public let endpoint: String

    /// Claude's documented Plugins page. Claude documents no install link or query.
    public static let pluginsURL = URL(string: "https://claude.ai/customize/plugins")!
    public static let marketplace = "AgentWorkforce/skills"

    public static let cloud = ClaudeChatPlugin(name: "agent-relay-sessions", displayName: "Agent Relay",
                                               destination: "Agent Relay Cloud (agentrelay.com)",
                                               endpoint: "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions")
    public static let aws = ClaudeChatPlugin(name: "agent-relay-sessions-aws", displayName: "Agent Relay — AWS production",
                                             destination: "Agent Relay AWS production (app.agentrelay.com)",
                                             endpoint: "https://api.public.agentrelay.com/cloud/api/v1/mcp/shared-sessions")

    public static let heading = "Connect Claude"
    public static let intro = "Connect your Agent Relay account to use shared conversations and Relay messages in Claude."
    public static let action = "Continue in Claude"
    public static let fallback = "Agent Relay not listed?"
    public static let copy = "Copy setup address"
    public static let organizationNote = "Your organization can add Agent Relay automatically for everyone."
    public static let unavailable = "This Agent Relay site does not have a Claude plugin yet."

    /// The package for an exact production site origin, optionally followed
    /// by `/cloud`. Every other site, staging and custom ones included, has
    /// none: guessing would point Connect at the wrong account.
    public static func forSite(_ siteURL: String) -> ClaudeChatPlugin? {
        var site = siteURL.trimmingCharacters(in: .whitespacesAndNewlines)
        while site.hasSuffix("/") { site.removeLast() }
        if site.hasSuffix("/cloud") { site.removeLast("/cloud".count) }
        switch site.lowercased() {
        case "https://agentrelay.com": return .cloud
        case "https://app.agentrelay.com", "https://api.public.agentrelay.com": return .aws
        default: return nil
        }
    }

    /// The steps on Claude's Plugins page, in Claude's own button names.
    public var steps: [String] {
        [
            "In Claude, choose “\(displayName)”, then Connect.",
            "Choose Add marketplace and paste the setup address.",
            "Turn on Sync automatically and add “\(displayName)”.",
            "Select Connect and sign in to \(destination) with the account you use here.",
        ]
    }

    /// Shown once Claude Desktop Chat is chosen and the account is signed in.
    public static func handoffShown(id: String, selected: Bool, state: String, supported: Bool = true) -> Bool {
        id == "claude-chat" && supported && selected && state != "signed_out"
    }
}
