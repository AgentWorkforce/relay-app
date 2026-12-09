import Foundation

/// A visible context chip and its qualified reference for Skip. The wire
/// message is ordinary text; the relay grants no access based on a chip.
public struct OrchestratorScope: Codable, Equatable, Identifiable, Sendable {
    public let kind: String
    public let title: String
    public let reference: String
    public var id: String { reference }
    public init(kind: String, title: String, reference: String) {
        self.kind = kind; self.title = title; self.reference = reference
    }
}
public enum OrchestratorDraft {
    private static let prefix = "[Agent Relay context]\n"
    private static let suffix = "\n[/Agent Relay context]\n\n"
    public static func message(_ text: String, scopes: [OrchestratorScope]) -> String {
        guard !scopes.isEmpty, let data = try? JSONEncoder().encode(scopes), let json = String(data: data, encoding: .utf8) else { return text }
        return prefix + json + suffix + text
    }
    public static func parse(_ message: String) -> (text: String, scopes: [OrchestratorScope]) {
        guard message.hasPrefix(prefix), let boundary = message.range(of: suffix),
              let data = String(message[message.index(message.startIndex, offsetBy: prefix.count)..<boundary.lowerBound]).data(using: .utf8),
              data.count <= 65_536,
              let scopes = try? JSONDecoder().decode([OrchestratorScope].self, from: data), scopes.count <= 50 else { return (message, []) }
        return (String(message[boundary.upperBound...]), scopes)
    }
    public static func visible(_ message: String) -> String {
        let parsed = parse(message)
        guard !parsed.scopes.isEmpty else { return message }
        return parsed.scopes.map { "\($0.kind) · \($0.title)" }.joined(separator: "\n") + "\n\n" + parsed.text
    }
}
