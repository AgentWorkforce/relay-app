import Foundation

/// The words of the New message dialog (desktop design Part B §4): pick
/// who first, then write.
public enum MessagePickCopy {
    public static let title = "New message"
    public static let close = "Close"
    public static let to = "To"
    public static let search = "Search agents on the relay…"
    public static let onRelay = "On the relay"
    public static let send = "Send"
    public static let queue = "Queue"
    public static let hint = "⌘↩"
    public static func found(_ count: Int) -> String { "\(count) on the relay" }
    public static func noMatch(_ query: String) -> String { "No agent on the relay matches “\(query)”." }
    public static func placeholder(_ agent: String) -> String { "What should @\(agent) do or know?" }
    public static func arrives(_ title: String, place: String) -> String { "Arrives in “\(title)” on \(place)" }
    public static func offline(_ agent: String) -> String { "\(agent) is offline. The message waits until it's back." }
    public static func sent(_ agent: String) -> String { "Sent to @\(agent)" }
    public static func remove(_ agent: String) -> String { "Remove @\(agent)" }
    public static let thisComputer = "this computer"
    public static let cloud = "Cloud"
}

/// An agent the dialog can pick.
public struct MessagePickOption: Equatable, Identifiable, Sendable {
    /// What the message is sent to: the exact address, else `@name`.
    public let endpoint: String
    public let name: String
    /// The session it runs in, when the roster says.
    public let title: String
    /// Where it runs: its machine, or Cloud.
    public let place: String
    public let provider: String?
    public let offline: Bool
    /// Another listed agent has the same name, so the chip names the place.
    public let shared: Bool

    public var id: String { endpoint }
}

public enum MessagePick {
    /// The roster's agents that match `query` (name, session or place; a
    /// leading "@" is ignored): running ones first, then by name.
    public static func options(_ roster: [RosterAgent], query: String) -> [MessagePickOption] {
        let agents = roster.filter { $0.kind == "agent" }
        var names: [String: Int] = [:]
        for agent in agents { names[agent.name.lowercased(), default: 0] += 1 }
        var words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if words.hasPrefix("@") { words.removeFirst() }
        return agents.map { agent in
            MessagePickOption(
                endpoint: agent.address ?? "@\(agent.name)", name: agent.name, title: agent.description,
                place: place(agent), provider: agent.provider, offline: agent.liveness == .offline,
                shared: (names[agent.name.lowercased()] ?? 0) > 1)
        }
        .filter { option in
            words.isEmpty || [option.name, option.title, option.place].contains {
                $0.localizedCaseInsensitiveContains(words)
            }
        }
        .sorted { ($0.offline ? 1 : 0, $0.name.lowercased()) < ($1.offline ? 1 : 0, $1.name.lowercased()) }
    }

    public static func place(_ agent: RosterAgent) -> String {
        if agent.where == .cloud { return MessagePickCopy.cloud }
        if let host = agent.host, !host.isEmpty { return host }
        return agent.where == .thisComputer ? MessagePickCopy.thisComputer : MessagePickCopy.cloud
    }

    /// The agent's name in an endpoint: `@bot` and `bot@box` are `bot`.
    public static func name(_ endpoint: String) -> String {
        var name = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.hasPrefix("@") { name.removeFirst() }
        if let at = name.firstIndex(of: "@") { name = String(name[..<at]) }
        return name
    }

    /// The option an endpoint names, from the roster.
    public static func option(_ endpoint: String, roster: [RosterAgent]) -> MessagePickOption? {
        let all = options(roster, query: "")
        return all.first { $0.endpoint == endpoint }
            ?? all.first { "@\($0.name)".caseInsensitiveCompare(endpoint) == .orderedSame }
    }
}
