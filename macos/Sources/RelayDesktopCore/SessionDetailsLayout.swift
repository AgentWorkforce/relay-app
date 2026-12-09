import Foundation

/// UI preferences shared by all local session detail views.
public enum SessionDetailsLayout {
    public static let widthKey = "agent-relay.desktop.details-width"
    public static let openKey = "agent-relay.desktop.details-open"
    public static let defaultWidth = 320.0
    public static let minimumWidth = 260.0
    public static let maximumWidth = 480.0

    public static func restoredWidth(_ value: Double) -> Double {
        value.isFinite && (minimumWidth...maximumWidth).contains(value) ? value : defaultWidth
    }

    public static func resizedWidth(_ value: Double) -> Double {
        value.isFinite ? min(maximumWidth, max(minimumWidth, value)) : defaultWidth
    }

    public static func keyboardWidth(_ value: Double, right: Bool, largeStep: Bool) -> Double {
        resizedWidth(value + (right ? 1 : -1) * (largeStep ? 48 : 16))
    }
}

/// An edit belongs to the session and agent that had focus. A later poll
/// or session selection cannot turn its blur callback into another rename.
public struct SessionAgentNameEdit: Equatable, Sendable {
    public let sessionKey: String
    public let agentName: String
    public let original: String
    public var draft: String

    public init(sessionKey: String, agentName: String, original: String) {
        self.sessionKey = sessionKey
        self.agentName = agentName
        self.original = original
        draft = original
    }

    public func requestedName(sessionKey: String, agentName: String, busy: Bool) -> String? {
        let value = draft.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "@")).lowercased()
        guard !busy, self.sessionKey == sessionKey, self.agentName == agentName,
              !value.isEmpty, value != original else { return nil }
        return value
    }
}
