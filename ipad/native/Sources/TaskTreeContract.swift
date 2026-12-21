import Foundation

// Wire DTOs matching the pinned Desktop task-tree contract.
public struct TaskTreeAgent: Codable, Equatable, Hashable, Sendable {
    public let agentId: String?
    public let agentName: String?

    public init(agentId: String? = nil, agentName: String? = nil) {
        self.agentId = agentId
        self.agentName = agentName
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case agentName = "agent_name"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decodeIfPresent(String.self, forKey: .agentId)
        self.agentName = try c.decodeIfPresent(String.self, forKey: .agentName)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.agentName, forKey: .agentName)
    }
}

/// `tasks.tree`'s result: every page of one traversal, merged, or why there
/// is none.
public struct TaskTreeAnswer: Codable, Equatable, Hashable, Sendable {
    /// One entry per orchestrator with active work: the agent that spawned
    /// the agents working its tasks, in the control plane's order.
    public let managers: [TaskTreeManager]
    public let outcome: TaskTreeOutcome
    /// The control plane's own words when the outcome is not `ok`.
    public let reason: String?
    /// Task trees whose root is done.
    public let settled: [TaskTreeNode]
    /// Where the tree came from: `workspace` (the control plane's task
    /// tree) or `local` (agents spawned on this computer, grouped by the
    /// agent that spawned them, while the workspace's tree is not
    /// available or cannot show who spawned whom).
    public let source: String?
    /// Active task trees whose orchestrator is unknown or hidden from this
    /// person.
    public let unmanaged: [TaskTreeNode]
    /// `checked` when agents hidden from this person were removed, or
    /// `unavailable` when the check could not run and every agent tied to a
    /// session was removed. Absent unless the outcome is `ok`.
    public let visibility: String?

    public init(managers: [TaskTreeManager], outcome: TaskTreeOutcome, reason: String? = nil, settled: [TaskTreeNode], source: String? = nil, unmanaged: [TaskTreeNode], visibility: String? = nil) {
        self.managers = managers
        self.outcome = outcome
        self.reason = reason
        self.settled = settled
        self.source = source
        self.unmanaged = unmanaged
        self.visibility = visibility
    }

    enum CodingKeys: String, CodingKey {
        case managers
        case outcome
        case reason
        case settled
        case source
        case unmanaged
        case visibility
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.managers = try c.decode([TaskTreeManager].self, forKey: .managers)
        self.outcome = try c.decode(TaskTreeOutcome.self, forKey: .outcome)
        self.reason = try c.decodeIfPresent(String.self, forKey: .reason)
        self.settled = try c.decode([TaskTreeNode].self, forKey: .settled)
        self.source = try c.decodeIfPresent(String.self, forKey: .source)
        self.unmanaged = try c.decode([TaskTreeNode].self, forKey: .unmanaged)
        self.visibility = try c.decodeIfPresent(String.self, forKey: .visibility)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.managers, forKey: .managers)
        try c.encode(self.outcome, forKey: .outcome)
        try c.encode(self.reason, forKey: .reason)
        try c.encode(self.settled, forKey: .settled)
        try c.encode(self.source, forKey: .source)
        try c.encode(self.unmanaged, forKey: .unmanaged)
        try c.encode(self.visibility, forKey: .visibility)
    }
}

/// An orchestrator and the task trees it manages.
public struct TaskTreeManager: Codable, Equatable, Hashable, Sendable {
    /// Its immutable Relaycast id.
    public let agentId: String
    public let agentName: String
    /// Its Relaycast roster kind (`agent`, …), when the roster names it.
    public let kind: String?
    /// Whether it is online now; absent when unknown.
    public let online: Bool?
    public let tasks: [TaskTreeNode]

    public init(agentId: String, agentName: String, kind: String? = nil, online: Bool? = nil, tasks: [TaskTreeNode] = []) {
        self.agentId = agentId
        self.agentName = agentName
        self.kind = kind
        self.online = online
        self.tasks = tasks
    }

    enum CodingKeys: String, CodingKey {
        case agentId = "agent_id"
        case agentName = "agent_name"
        case kind
        case online
        case tasks
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.agentId = try c.decode(String.self, forKey: .agentId)
        self.agentName = try c.decode(String.self, forKey: .agentName)
        self.kind = try c.decodeIfPresent(String.self, forKey: .kind)
        self.online = try c.decodeIfPresent(Bool.self, forKey: .online)
        self.tasks = try c.decodeIfPresent([TaskTreeNode].self, forKey: .tasks) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.agentId, forKey: .agentId)
        try c.encode(self.agentName, forKey: .agentName)
        try c.encode(self.kind, forKey: .kind)
        try c.encode(self.online, forKey: .online)
        try c.encode(self.tasks, forKey: .tasks)
    }
}

/// One Relay task, the agent working it and its sub-tasks.
public struct TaskTreeNode: Codable, Equatable, Hashable, Sendable {
    public let children: [TaskTreeNode]
    /// `pending`, `passing`, `failing` or `unknown`.
    public let ciState: String?
    /// From `started_at` to completion, or to when the answer was made.
    public let elapsedMs: Int64?
    public let id: String
    /// The owner's Relay address, when known.
    public let ownerAddress: String?
    /// The agent working the task, by immutable id and name; absent when
    /// unassigned or hidden from this person.
    public let ownerAgentId: String?
    public let ownerAgentName: String?
    public let parentTaskId: String?
    /// `open`, `draft`, `merged` or `closed`.
    public let prState: String?
    public let prUrl: String?
    /// `on_track`, `due_soon`, `overdue`, `stalled`, `dropped`,
    /// `blocked_on_decision`, `completed` or `unknown`.
    public let reconcileState: String?
    public let reportsTo: TaskTreeAgent?
    public let sessionId: String?
    public let sessionSource: String?
    /// The owner's launch: `reserved`, `accepted`, `ready`, `failed`,
    /// `releasing`, `released` or `unknown`.
    public let spawnState: String?
    /// ISO-8601.
    public let startedAt: String?
    /// `todo`, `in_progress` or `settled`.
    public let status: String
    public let title: String
    /// ISO-8601.
    public let updatedAt: String?

    public init(children: [TaskTreeNode] = [], ciState: String? = nil, elapsedMs: Int64? = nil, id: String, ownerAddress: String? = nil, ownerAgentId: String? = nil, ownerAgentName: String? = nil, parentTaskId: String? = nil, prState: String? = nil, prUrl: String? = nil, reconcileState: String? = nil, reportsTo: TaskTreeAgent? = nil, sessionId: String? = nil, sessionSource: String? = nil, spawnState: String? = nil, startedAt: String? = nil, status: String = "", title: String, updatedAt: String? = nil) {
        self.children = children
        self.ciState = ciState
        self.elapsedMs = elapsedMs
        self.id = id
        self.ownerAddress = ownerAddress
        self.ownerAgentId = ownerAgentId
        self.ownerAgentName = ownerAgentName
        self.parentTaskId = parentTaskId
        self.prState = prState
        self.prUrl = prUrl
        self.reconcileState = reconcileState
        self.reportsTo = reportsTo
        self.sessionId = sessionId
        self.sessionSource = sessionSource
        self.spawnState = spawnState
        self.startedAt = startedAt
        self.status = status
        self.title = title
        self.updatedAt = updatedAt
    }

    enum CodingKeys: String, CodingKey {
        case children
        case ciState = "ci_state"
        case elapsedMs = "elapsed_ms"
        case id
        case ownerAddress = "owner_address"
        case ownerAgentId = "owner_agent_id"
        case ownerAgentName = "owner_agent_name"
        case parentTaskId = "parent_task_id"
        case prState = "pr_state"
        case prUrl = "pr_url"
        case reconcileState = "reconcile_state"
        case reportsTo = "reports_to"
        case sessionId = "session_id"
        case sessionSource = "session_source"
        case spawnState = "spawn_state"
        case startedAt = "started_at"
        case status
        case title
        case updatedAt = "updated_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.children = try c.decodeIfPresent([TaskTreeNode].self, forKey: .children) ?? []
        self.ciState = try c.decodeIfPresent(String.self, forKey: .ciState)
        self.elapsedMs = try c.decodeIfPresent(Int64.self, forKey: .elapsedMs)
        self.id = try c.decode(String.self, forKey: .id)
        self.ownerAddress = try c.decodeIfPresent(String.self, forKey: .ownerAddress)
        self.ownerAgentId = try c.decodeIfPresent(String.self, forKey: .ownerAgentId)
        self.ownerAgentName = try c.decodeIfPresent(String.self, forKey: .ownerAgentName)
        self.parentTaskId = try c.decodeIfPresent(String.self, forKey: .parentTaskId)
        self.prState = try c.decodeIfPresent(String.self, forKey: .prState)
        self.prUrl = try c.decodeIfPresent(String.self, forKey: .prUrl)
        self.reconcileState = try c.decodeIfPresent(String.self, forKey: .reconcileState)
        self.reportsTo = try c.decodeIfPresent(TaskTreeAgent.self, forKey: .reportsTo)
        self.sessionId = try c.decodeIfPresent(String.self, forKey: .sessionId)
        self.sessionSource = try c.decodeIfPresent(String.self, forKey: .sessionSource)
        self.spawnState = try c.decodeIfPresent(String.self, forKey: .spawnState)
        self.startedAt = try c.decodeIfPresent(String.self, forKey: .startedAt)
        self.status = try c.decodeIfPresent(String.self, forKey: .status) ?? ""
        self.title = try c.decode(String.self, forKey: .title)
        self.updatedAt = try c.decodeIfPresent(String.self, forKey: .updatedAt)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(self.children, forKey: .children)
        try c.encode(self.ciState, forKey: .ciState)
        try c.encode(self.elapsedMs, forKey: .elapsedMs)
        try c.encode(self.id, forKey: .id)
        try c.encode(self.ownerAddress, forKey: .ownerAddress)
        try c.encode(self.ownerAgentId, forKey: .ownerAgentId)
        try c.encode(self.ownerAgentName, forKey: .ownerAgentName)
        try c.encode(self.parentTaskId, forKey: .parentTaskId)
        try c.encode(self.prState, forKey: .prState)
        try c.encode(self.prUrl, forKey: .prUrl)
        try c.encode(self.reconcileState, forKey: .reconcileState)
        try c.encode(self.reportsTo, forKey: .reportsTo)
        try c.encode(self.sessionId, forKey: .sessionId)
        try c.encode(self.sessionSource, forKey: .sessionSource)
        try c.encode(self.spawnState, forKey: .spawnState)
        try c.encode(self.startedAt, forKey: .startedAt)
        try c.encode(self.status, forKey: .status)
        try c.encode(self.title, forKey: .title)
        try c.encode(self.updatedAt, forKey: .updatedAt)
    }
}

/// Whether the tree could be read for this person.
public enum TaskTreeOutcome: String, Codable, CaseIterable, Hashable, Sendable {
    case ok
    /// Not served here: no route (an older control plane), switched off, or
    /// the traversal could not be completed.
    case unavailable
    /// Refused for this person or workspace.
    case denied

    /// A value this build does not know reads as `unavailable`.
    public init(from decoder: Decoder) throws {
        self = TaskTreeOutcome(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unavailable
    }
}
