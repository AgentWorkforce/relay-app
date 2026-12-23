import Foundation

/// The Agents page as rows: each orchestrator with the tasks its agents work
/// (By agent), or each task with the agents working it (By task), from one
/// `tasks.tree` answer. GTK draws the same outline (`gtk/src/models/task_tree.rs`).
public enum TaskTreeGrouping: String, CaseIterable, Identifiable, Sendable {
    case byAgent, byTask

    public var id: String { rawValue }
    public var title: String { self == .byAgent ? "By agent" : "By task" }
}

/// What sits at the right of a task row.
public enum TaskTreeAccessory: Equatable, Sendable {
    /// A pull request: opens `url`.
    case pullRequest(url: String, tint: Tint)
    /// The task is done.
    case settled
    /// The agent's launch failed, or its work stalled or was dropped.
    case attention(elapsed: String?)
    /// An agent is working the task.
    case working
    /// Not started: shown dimmed, with how long it has waited.
    case waiting(elapsed: String?)

    public enum Tint: Equatable, Sendable { case passing, failing, merged, neutral }

    public static func of(_ node: TaskTreeNode) -> TaskTreeAccessory {
        let elapsed = node.elapsedMs.map(TaskTreeOutline.compactElapsed)
        if let url = node.prUrl, !url.isEmpty {
            return .pullRequest(url: url, tint: tint(pr: node.prState, ci: node.ciState))
        }
        if node.status == "settled" { return .settled }
        if node.spawnState == "failed" || node.reconcileState == "stalled" || node.reconcileState == "dropped" {
            return .attention(elapsed: elapsed)
        }
        if node.status == "in_progress" { return .working }
        return .waiting(elapsed: elapsed)
    }

    public static func tint(pr: String?, ci: String?) -> Tint {
        if pr == "merged" { return .merged }
        if pr == "closed" { return .neutral }
        if ci == "failing" { return .failing }
        if ci == "passing" || pr == "open" || pr == "draft" { return .passing }
        return .neutral
    }

    /// Words for the accessory, for its tooltip and for VoiceOver.
    public var label: String {
        switch self {
        case .pullRequest(_, let tint):
            switch tint {
            case .passing: return "Pull request, checks passing"
            case .failing: return "Pull request, checks failing"
            case .merged: return "Pull request merged"
            case .neutral: return "Pull request"
            }
        case .settled: return "Done"
        case .attention(let elapsed): return "Needs attention" + (elapsed.map { ", \($0)" } ?? "")
        case .working: return "Working"
        case .waiting(let elapsed): return "Not started" + (elapsed.map { ", waiting \($0)" } ?? "")
        }
    }
}

/// One drawn row of the outline.
public struct TaskTreeRow: Identifiable, Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        /// An orchestrator (By agent) heading its group.
        case manager(online: Bool?)
        /// A group with no agent of its own: no orchestrator, or done work.
        case section
        /// A task (By agent), or a root task heading its group (By task).
        case task
        /// The agent working a task (By task).
        case agent
    }

    public let id: String
    public let kind: Kind
    /// How far it is indented under its group's heading: 0 for headings.
    public let depth: Int
    public let title: String
    /// Under or beside the title: the agent working a task, or the task an
    /// agent works.
    public let detail: String?
    /// At the right of a heading: when its work last changed (`22m`).
    public let trailing: String?
    public let accessory: TaskTreeAccessory?
    /// The agent a click messages: its address when known, else its name.
    public let agentEndpoint: String?
    /// The local session a click opens, when the task's agent has one.
    public let sessionID: String?
    public let sessionSource: String?
    /// The group this row belongs to; headings name their own.
    public let group: String
    /// Not started: drawn dimmed.
    public let dimmed: Bool
}

/// One collapsible group: a heading and its rows.
public struct TaskTreeGroup: Identifiable, Equatable, Sendable {
    public let id: String
    public let heading: TaskTreeRow
    public let rows: [TaskTreeRow]
    /// Done work starts collapsed.
    public let collapsedByDefault: Bool
}

public enum TaskTreeOutline {
    public static let noOrchestrator = "No orchestrator"
    public static let done = "Done"
    public static let unassigned = "Unassigned"
    /// Shown while the tree is built from this computer's spawns.
    public static let localNote = "Showing agents spawned on this computer. Your workspace's task tree isn't available yet."

    public static func groups(_ tree: TaskTreeAnswer, by grouping: TaskTreeGrouping, now: Date = Date()) -> [TaskTreeGroup] {
        switch grouping {
        case .byAgent: return byAgent(tree, now: now)
        case .byTask: return byTask(tree, now: now)
        }
    }

    /// Whether the answer has any task to show.
    public static func isEmpty(_ tree: TaskTreeAnswer) -> Bool {
        tree.managers.allSatisfy(\.tasks.isEmpty) && tree.unmanaged.isEmpty && tree.settled.isEmpty
    }

    // MARK: By agent

    static func byAgent(_ tree: TaskTreeAnswer, now: Date) -> [TaskTreeGroup] {
        var groups: [TaskTreeGroup] = tree.managers.map { manager in
            let id = "manager:\(manager.agentId)"
            let heading = TaskTreeRow(
                id: id, kind: .manager(online: manager.online), depth: 0, title: manager.agentName,
                detail: nil, trailing: newest(manager.tasks, now: now), accessory: nil,
                agentEndpoint: manager.agentName, sessionID: nil, sessionSource: nil, group: id, dimmed: false
            )
            return TaskTreeGroup(id: id, heading: heading, rows: taskRows(manager.tasks, depth: 1, group: id), collapsedByDefault: false)
        }
        if !tree.unmanaged.isEmpty {
            groups.append(section("unmanaged", noOrchestrator, tree.unmanaged, now: now, collapsed: false))
        }
        if !tree.settled.isEmpty {
            groups.append(section("settled", done, tree.settled, now: now, collapsed: true))
        }
        return groups
    }

    private static func section(_ id: String, _ title: String, _ nodes: [TaskTreeNode], now: Date, collapsed: Bool) -> TaskTreeGroup {
        let id = "section:\(id)"
        let heading = TaskTreeRow(id: id, kind: .section, depth: 0, title: title, detail: nil,
                                  trailing: newest(nodes, now: now), accessory: nil, agentEndpoint: nil,
                                  sessionID: nil, sessionSource: nil, group: id, dimmed: false)
        return TaskTreeGroup(id: id, heading: heading, rows: taskRows(nodes, depth: 1, group: id), collapsedByDefault: collapsed)
    }

    private static func taskRows(_ nodes: [TaskTreeNode], depth: Int, group: String) -> [TaskTreeRow] {
        nodes.flatMap { node in
            [taskRow(node, depth: depth, group: group)] + taskRows(node.children, depth: depth + 1, group: group)
        }
    }

    private static func taskRow(_ node: TaskTreeNode, depth: Int, group: String) -> TaskTreeRow {
        let accessory = TaskTreeAccessory.of(node)
        return TaskTreeRow(
            id: "\(group)|task:\(node.id)", kind: .task, depth: depth, title: node.title,
            detail: node.ownerAgentName ?? unassigned, trailing: nil, accessory: accessory,
            agentEndpoint: endpoint(node), sessionID: node.sessionId, sessionSource: node.sessionSource,
            group: group, dimmed: isWaiting(accessory)
        )
    }

    // MARK: By task

    static func byTask(_ tree: TaskTreeAnswer, now: Date) -> [TaskTreeGroup] {
        let active = tree.managers.flatMap(\.tasks) + tree.unmanaged
        var groups = active.map { taskGroup($0, collapsed: false) }
        if !tree.settled.isEmpty {
            groups.append(section("settled", done, tree.settled, now: now, collapsed: true))
        }
        return groups
    }

    private static func taskGroup(_ root: TaskTreeNode, collapsed: Bool) -> TaskTreeGroup {
        let id = "task:\(root.id)"
        let accessory = TaskTreeAccessory.of(root)
        let heading = TaskTreeRow(
            id: id, kind: .task, depth: 0, title: root.title,
            detail: root.reportsTo?.agentName.map { "Orchestrator: \($0)" }, trailing: nil, accessory: accessory,
            agentEndpoint: endpoint(root), sessionID: root.sessionId, sessionSource: root.sessionSource,
            group: id, dimmed: isWaiting(accessory)
        )
        // A task nobody owns yet has no agent row: "Unassigned" is not an agent.
        let owner = root.ownerAgentName.map { name in
            TaskTreeRow(
                id: "\(id)|agent:\(root.id)", kind: .agent, depth: 1, title: name,
                detail: nil, trailing: nil, accessory: nil, agentEndpoint: endpoint(root),
                sessionID: root.sessionId, sessionSource: root.sessionSource, group: id, dimmed: false
            )
        }
        let rows = (owner.map { [$0] } ?? []) + agentRows(root.children, depth: 1, group: id)
        return TaskTreeGroup(id: id, heading: heading, rows: rows, collapsedByDefault: collapsed)
    }

    private static func agentRows(_ nodes: [TaskTreeNode], depth: Int, group: String) -> [TaskTreeRow] {
        nodes.flatMap { node -> [TaskTreeRow] in
            let accessory = TaskTreeAccessory.of(node)
            // A sub-task nobody owns yet shows as the task itself, not as an agent.
            let owned = node.ownerAgentName != nil
            let row = TaskTreeRow(
                id: "\(group)|agent:\(node.id)", kind: owned ? .agent : .task, depth: depth,
                title: node.ownerAgentName ?? node.title, detail: owned ? node.title : nil, trailing: nil,
                accessory: accessory, agentEndpoint: endpoint(node),
                sessionID: node.sessionId, sessionSource: node.sessionSource, group: group, dimmed: isWaiting(accessory)
            )
            return [row] + agentRows(node.children, depth: depth + 1, group: group)
        }
    }

    // MARK: Pieces

    private static func endpoint(_ node: TaskTreeNode) -> String? {
        node.ownerAddress ?? node.ownerAgentName
    }

    private static func isWaiting(_ accessory: TaskTreeAccessory) -> Bool {
        if case .waiting = accessory { return true }
        return false
    }

    /// How long ago the newest change among `nodes` and their children was.
    static func newest(_ nodes: [TaskTreeNode], now: Date) -> String? {
        func dates(_ nodes: [TaskTreeNode]) -> [Date] {
            nodes.flatMap { node in [node.updatedAt.flatMap(parse)].compactMap { $0 } + dates(node.children) }
        }
        guard let latest = dates(nodes).max() else { return nil }
        return compactElapsed(Int64(max(0, now.timeIntervalSince(latest)) * 1000))
    }

    /// `now`, `22m`, `3h` or `1d`.
    public static func compactElapsed(_ ms: Int64) -> String {
        let seconds = max(0, ms) / 1000
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(seconds / 60)m" }
        if seconds < 86_400 { return "\(seconds / 3600)h" }
        return "\(seconds / 86_400)d"
    }

    static func parse(_ text: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
    }
}
