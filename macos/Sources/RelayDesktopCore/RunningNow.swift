import Foundation

/// The Orchestrator's "Running now" panel (spec Part B §3.3): one row per
/// work stream with a running session or one waiting on you, from Skip's
/// projects. `gtk/src/models/running_now.rs` on Linux and Windows.
/// The panel's width (spec Part A §6.1): 288 to start, dragged between
/// 240 and 440.
public enum RunningNowWidth {
    public static let standard = 288.0
    public static let minimum = 240.0
    public static let maximum = 440.0
    public static func clamp(_ width: Double) -> Double {
        width.isFinite ? min(max(width, minimum), maximum) : standard
    }
}

public enum RunningNowCopy {
    public static let title = "Running now"
    public static let tasks = "Tasks"
    public static let empty = "Nothing is running. When an agent starts, it shows up here."
    public static let hide = "Hide running now"
    public static func waiting(_ count: Int) -> String { "\(count) wait on you" }
    public static func open(_ streams: Int) -> String {
        "Open running now, \(streams) \(streams == 1 ? "task" : "tasks") running"
    }
    /// A folded panel's badge: the count, `99+` above 99.
    public static func badge(_ count: Int) -> String { count > 99 ? "99+" : "\(count)" }
}

public struct RunningStream: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    /// What is being done right now: the title of the session that moved last.
    public let now: String
    /// The session `now` names; a click opens it.
    public let latest: ProjectSession?
    public let agents: Int
    public let waiting: Int
    /// The share of its sessions that are done, at least 12 % so the pie shows.
    public let done: Double

    /// `Fix login: 3 agents, 40% done, 1 waiting on you`.
    public var help: String {
        var parts = ["\(agents) \(agents == 1 ? "agent" : "agents")", "\(Int((rawDone * 100).rounded()))% done"]
        if waiting > 0 { parts.append("\(waiting) waiting on you") }
        return "\(name): " + parts.joined(separator: ", ")
    }

    let rawDone: Double

    init(_ topic: WorkTopic) {
        id = topic.id
        name = topic.name
        let latest = topic.sessions.enumerated().max { lhs, rhs in
            let left = lhs.element.lastActiveAt.flatMap(WorkTopic.date) ?? .distantPast
            let right = rhs.element.lastActiveAt.flatMap(WorkTopic.date) ?? .distantPast
            return left == right ? lhs.offset > rhs.offset : left < right
        }?.element
        self.latest = latest
        now = latest?.title ?? topic.summary
        agents = topic.sessions.count
        waiting = topic.sessions.filter { $0.state == .needsYou }.count
        let finished = topic.sessions.filter { $0.state == .done }.count
        rawDone = topic.sessions.isEmpty ? 0 : Double(finished) / Double(topic.sessions.count)
        done = max(rawDone, 0.12)
    }

    /// The streams with a running session or one waiting on you: waiting
    /// first, then the most agents.
    public static func list(_ topics: [WorkTopic]) -> [RunningStream] {
        topics.filter { $0.sessions.contains { $0.state == .working || $0.state == .needsYou } }
            .map(RunningStream.init)
            .enumerated()
            .sorted { lhs, rhs in
                let left = lhs.element, right = rhs.element
                if (left.waiting > 0) != (right.waiting > 0) { return left.waiting > 0 }
                if left.agents != right.agents { return left.agents > right.agents }
                return lhs.offset < rhs.offset
            }
            .map(\.element)
    }
}
