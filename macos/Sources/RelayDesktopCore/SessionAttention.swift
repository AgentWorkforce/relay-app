import Foundation

/// The one state a session row leads with. Ordered most urgent first.
public enum SessionAttention: Int, CaseIterable, Comparable, Codable, Sendable {
    case needsYou, working, idle, finished

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }

    public var title: String {
        switch self {
        case .needsYou: return "Needs you"
        case .working: return "Working"
        case .idle: return "Idle"
        case .finished: return "Finished"
        }
    }

    /// Whether `is:active` matches: a turn is under way or waits for the
    /// person, or the session runs with no turn record. The core's session
    /// query draws the same line (`SessionQueryPresentation::activity_status`).
    public var isActive: Bool { self == .needsYou || self == .working }

    public var symbol: String {
        switch self {
        case .needsYou: return "exclamationmark.circle.fill"
        case .working: return "circle.dotted.circle"
        case .idle: return "circle"
        case .finished: return "checkmark.circle"
        }
    }

}

/// A session's status in the Sessions list: the core's reading of it and
/// nothing else. `sessions.activity` reports every session that has not
/// ended, each with a state, so a session without a reading has ended.
///
/// Skip's classification of the work (needs you, ready, done) is derived
/// from the transcript some minutes ago. It is shown as its own fact and
/// never decides the status.
public struct SessionStatus: Equatable, Sendable {
    public let attention: SessionAttention
    public let label: String

    /// What a status reads before the core has been asked, and for a state
    /// this build does not know.
    public static let unread = "—"

    /// `known` is whether the core's readings have arrived: until they have,
    /// no reading is not an answer. `archived` is the thread's own archive
    /// flag or Agent Relay's, a fact apart from what the session is doing.
    public init(reading: SessionLive?, archived: Bool = false, known: Bool = true) {
        if archived { self.init(.finished, "Archived"); return }
        guard known else { self.init(.idle, Self.unread); return }
        guard let reading else { self.init(.finished, SessionAttention.finished.title); return }
        switch reading.state {
        case .waitingForYou: self.init(.needsYou, "Waiting for you")
        case .thinking: self.init(.working, "Thinking")
        case .tool: self.init(.working, reading.detail.map { "Running \($0)" } ?? "Running a tool")
        case .running: self.init(.working, "Running")
        case .idle: self.init(.idle, SessionAttention.idle.title)
        case .ended: self.init(.finished, SessionAttention.finished.title)
        case .unknown: self.init(.idle, Self.unread)
        }
    }

    private init(_ attention: SessionAttention, _ label: String) {
        self.attention = attention
        self.label = label
    }
}

/// What one session's harness records about it right now, as the Sessions
/// list uses it. The core's reading also carries a time and the captured
/// facts, which change without changing what a row draws.
public struct SessionLive: Equatable, Sendable {
    public let state: SessionActivityState
    public let detail: String?
    /// The harness's own archive flag, when it records one.
    public let archived: Bool?

    public init(state: SessionActivityState, detail: String? = nil, archived: Bool? = nil) {
        self.state = state
        self.detail = detail
        self.archived = archived
    }

    public init(_ activity: SessionLiveActivity) {
        let detail = activity.detail?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.init(state: activity.state, detail: detail?.isEmpty == false ? detail : nil,
                  archived: activity.lifecycle?.archived)
    }

    public init(_ activity: SessionHistoryActivity) {
        let detail = activity.detail?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.init(state: activity.state, detail: detail?.isEmpty == false ? detail : nil,
                  archived: activity.lifecycle?.archived)
    }

    /// The line a row shows when nothing better describes the session:
    /// what it waits for or the tool it runs. A session that is thinking,
    /// idle, ended or unknown has none: its state mark already says so.
    public var line: String? {
        switch state {
        case .waitingForYou: return detail.map { "Waiting for you: \($0)" } ?? "Waiting for you"
        case .tool: return detail.map { "Running \($0)" } ?? "Running a tool"
        case .thinking, .running, .idle, .ended, .unknown: return nil
        }
    }

    /// The readings as the core's session query takes them: each session's
    /// state by its row's key. `rowKeys` names the row of each session the
    /// core lists as running.
    public static func queryStates(live: [Target: SessionLive], byKey: [String: SessionLive],
                                   rowKeys: [Target: String]) -> [String: SessionActivityState] {
        var states = byKey.mapValues(\.state)
        // A running session's own reading is the one its row shows.
        for (target, reading) in live { if let key = rowKeys[target] { states[key] = reading.state } }
        return states
    }

    /// The core's readings by session. A session with no reading has no entry.
    public static func index(_ activities: [SessionLiveActivity]) -> [Target: SessionLive] {
        Dictionary(activities.map { ($0.target, SessionLive($0)) }, uniquingKeysWith: { first, _ in first })
    }

    /// The core's readings of sessions it does not list as running here
    /// (an Antigravity conversation, a Cursor editor conversation), by the
    /// Sessions list's row id, `SOURCE:SESSION_ID`.
    public static func historyIndex(_ activities: [SessionHistoryActivity]?) -> [String: SessionLive] {
        Dictionary((activities ?? []).map { ("\($0.source):\($0.sessionId)", SessionLive($0)) },
                   uniquingKeysWith: { first, _ in first })
    }
}

/// What Skip's project view says about one session.
public struct SessionWork: Equatable, Sendable {
    public let state: SkipWorkState
    public let reason: String
    public let group: String

    public init(state: SkipWorkState, reason: String, group: String) {
        self.state = state
        self.reason = reason
        self.group = group
    }
}

/// Skip's project view, keyed for the Sessions list. A session belongs to the
/// first work group that lists it.
public struct SessionWorkIndex: Equatable, Sendable {
    public static let ungrouped = "Ungrouped"
    public private(set) var sessions: [String: SessionWork] = [:]
    public private(set) var groupSummaries: [String: String] = [:]
    public var isEmpty: Bool { sessions.isEmpty }

    public init() {}

    public init(report: ProjectsReport?) {
        for project in report?.projects ?? [] {
            let name = project.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { continue }
            let summary = project.summary.trimmingCharacters(in: .whitespacesAndNewlines)
            if !summary.isEmpty, groupSummaries[name] == nil { groupSummaries[name] = summary }
            for session in project.sessions where sessions[session.key] == nil {
                sessions[session.key] = SessionWork(state: session.state,
                    reason: session.reason.trimmingCharacters(in: .whitespacesAndNewlines), group: name)
            }
        }
    }

    /// `key` is `SOURCE:ID`, the id of an uploaded session's row.
    public func work(for key: String) -> SessionWork? { sessions[key] }
}
