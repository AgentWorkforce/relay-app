import Foundation

/// The relay's delivery frame is transport metadata. Chat shows the body
/// and sender without the routing instructions inside the frame.
public struct ChatRelayMessage {
    public let label: String
    public let body: String
    /// The relay's id for the message, when its frame carries one.
    public let messageID: String?

    public init?(_ text: String, throughRelay: Bool) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("[via Agent Relay") || trimmed.hasPrefix("[Agent Relay native input") else {
            if !throughRelay { return nil }
            label = "⇄ Agent Relay"
            body = text
            messageID = nil
            return
        }

        let lines = trimmed.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline).map(String.init)
        let header = lines[0]
        // A typed or quoted frame without a message identifier should not
        // claim that a separate person or agent sent it.
        let identified = header.range(of: #" message [0-9]{6,}"#, options: .regularExpression)
        messageID = identified.map { String(header[$0].drop { !$0.isNumber }) }
        let sender = identified.flatMap { _ in
            header.components(separatedBy: "from @").dropFirst().first?
                .prefix { !$0.isWhitespace && $0 != "]" }
        }
        label = sender.map { "⇄ Agent Relay · from @\($0)" } ?? "⇄ Agent Relay"
        var contents = lines.dropFirst().prefix { !$0.hasPrefix("[end of Agent Relay message") }
        while let line = contents.first, line.isEmpty || Self.isRoutingHint(line) { contents = contents.dropFirst() }
        body = contents.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        if body.isEmpty { return nil }
    }

    private static func isRoutingHint(_ line: String) -> Bool {
        ["[reply:", "[without those tools:", "[route:", "[Peer requests"].contains { line.hasPrefix($0) }
    }
}
