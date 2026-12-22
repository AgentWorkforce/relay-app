import Foundation

/// The words the session details panel's "Who can read" section uses;
/// `gtk/src/models/session_audience.rs` has the same. The core decides who
/// reads a session and what its owner may change (`sessions.audience`);
/// this only lays that out.
public enum SessionAudienceCopy {
    public static let title = "Who can read"
    public static let loading = "Checking who can read this session…"
    public static let makePrivate = "Make private"
    public static let makePrivateHelp = "Only you and your agents can read it. Teams and people it's shared with lose access."
    public static let shareWorkspace = "Share with the workspace"
    public static let shareWorkspaceHelp = "Everyone in this workspace can read it, except guests."
    public static let people = "People"
    public static let remove = "Remove"
    public static let email = "Email"
    public static let sharePerson = "Share"
    public static let sharePersonHelp = "Share with someone in this workspace by their email."
    public static let retry = "Try again"
    public static let saving = "Saving…"
    public static let peopleLocked = "A former member still has access to this session. Ask an administrator to clear it before changing people."
    public static let unavailable = "Agent Relay couldn't be reached. Try again."

    /// "Stop sharing with Finn".
    public static func removeHelp(_ name: String) -> String { "Stop sharing with \(name)" }
}

/// What the section shows for the selected session.
public enum SessionAudienceSection: Equatable, Sendable {
    /// Not an uploaded session, or the server doesn't manage access.
    case hidden
    case loading
    /// A line and nothing to change: someone else's session.
    case readOnly(String)
    /// The read failed for a reason a retry may fix.
    case failed(String)
    /// The session's audience, with an optional note from the last change.
    case shown(SessionAudience, note: String?, busy: Bool)

    /// The section for an answer that has arrived; `busy` while a change is
    /// being made.
    public static func of(_ answer: SessionAudienceAnswer, busy: Bool) -> SessionAudienceSection {
        let message = answer.message ?? ""
        if let audience = answer.audience {
            return .shown(audience, note: answer.ok ? nil : message, busy: busy)
        }
        switch answer.code {
        case "not_configured", "not_found": return .hidden
        case "not_owner": return .readOnly(message)
        default: return .failed(message)
        }
    }
}

/// The audience labels known for one account ("Private", "Shared with
/// Design +2"), and which sessions were asked for. Each session is asked for
/// once; one an outage left unlabeled is asked for again when next shown.
/// `AudienceLabels` in `gtk/src/models/session_audience.rs` matches it.
public struct SessionAudienceLabelCache: Equatable, Sendable {
    /// The most sessions one `sessions.audience.labels` call asks for.
    public static let batch = 50

    public private(set) var identity: String
    private var labels: [String: String?] = [:]
    private var asked: Set<String> = []

    public init(identity: String = "") { self.identity = identity }

    private mutating func view(_ identity: String) {
        if identity != self.identity { self = SessionAudienceLabelCache(identity: identity) }
    }

    /// The sessions among `shown` to ask for now, marked as asked.
    public mutating func wanted(_ identity: String, _ shown: [String]) -> [String] {
        view(identity)
        var wanted: [String] = []
        for id in shown where wanted.count < Self.batch && asked.insert(id).inserted {
            wanted.append(id)
        }
        return wanted
    }

    /// Keeps `answer`'s labels for `asked`; a session it left out may be
    /// asked for again.
    public mutating func answered(_ identity: String, asked ids: [String], _ answer: SessionAudienceLabels) {
        guard identity == self.identity else { return }
        for id in ids {
            if let entry = answer.labels.first(where: { $0.sessionId == id }) {
                labels[id] = .some(entry.label)
            } else {
                asked.remove(id)
            }
        }
    }

    /// The label from a fresh read of one session's audience.
    public mutating func set(_ identity: String, _ sessionID: String, _ label: String?) {
        view(identity)
        asked.insert(sessionID)
        labels[sessionID] = .some(label)
    }

    /// `sessionID`'s label for the account `identity`, when one is known.
    public func label(_ identity: String, _ sessionID: String) -> String? {
        identity == self.identity ? labels[sessionID] ?? nil : nil
    }
}
