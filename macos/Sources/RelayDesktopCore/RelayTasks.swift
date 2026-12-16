import Foundation

/// Wire names deliberately match the workspace Tasks REST API.
public struct RelayTask: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var title: String
    public var notes: String = ""
    public var due_at: String?
    public var status: String = "todo"
    public var owner_kind: String?
    public var owner_agent_id: String?
    public var owner_agent_name: String?
    public var owner_user_id: String?
    public var session_id: String?
    public var spawn_id: String?
    public var result_summary: String?
    public var result_url: String?
    public var revision: Int = 1
    public var overdue: Bool = false
    public var due_today: Bool = false
    public var owned: Bool { owner_kind != nil }
    public var ownerLabel: String { owner_agent_name ?? (owner_kind == "person" ? "Person" : "Unassigned") }
    public var dueDate: Date? {
        guard let due_at else { return nil }
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let value = parser.date(from: due_at) { return value }
        parser.formatOptions = [.withInternetDateTime]
        if let value = parser.date(from: due_at) { return value }
        let dateOnly = DateFormatter(); dateOnly.dateFormat = "yyyy-MM-dd"
        dateOnly.locale = Locale(identifier: "en_US_POSIX")
        return dateOnly.date(from: due_at)
    }
    public init(id: String = UUID().uuidString, title: String) { self.id = id; self.title = title }
}

public struct RelayTaskList: Codable, Sendable {
    public var owned: [RelayTask]
    public var unassigned: [RelayTask]
    public init(owned: [RelayTask] = [], unassigned: [RelayTask] = []) { self.owned = owned; self.unassigned = unassigned }
    public var sections: [(title: String, tasks: [RelayTask])] {
        func sorted(_ tasks: [RelayTask]) -> [RelayTask] {
            tasks.sorted {
                let a = $0.dueDate ?? .distantFuture, b = $1.dueDate ?? .distantFuture
                return a == b ? $0.id < $1.id : a < b
            }
        }
        return [("Owned", sorted(owned)), ("Unassigned", sorted(unassigned))]
    }
}

public struct RelayTaskTarget: Codable, Hashable, Identifiable, Sendable {
    public var node_id: String
    public var name: String
    public var allowed: Bool
    public var harnesses: [String]
    public var id: String { node_id }
    public var isEligible: Bool {
        allowed && ![node_id, name].contains { $0.lowercased().hasPrefix("ip-10-") || $0.lowercased().contains(".ec2.") }
    }
    public var supportedHarnesses: [String] { harnesses.filter { ["codex", "claude"].contains($0) } }
}

public protocol RelayTasksClient: Sendable {
    func list() async throws -> RelayTaskList
    func save(_ task: RelayTask, creating: Bool) async throws
    func targets() async throws -> [RelayTaskTarget]
    func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) async throws
}

public struct CoreRelayTasksClient: RelayTasksClient {
    let core: CoreClient
    let workspaceID: String
    public init(core: CoreClient, workspaceID: String) { self.core = core; self.workspaceID = workspaceID }
    private func request(_ operation: String, id: String? = nil, body: JSONValue? = nil) async throws -> JSONValue {
        try await core.tasksRequest(TasksRequestParams(body: body, operation: operation, taskId: id, timezone: TimeZone.current.identifier, workspaceId: workspaceID))
    }
    public func list() async throws -> RelayTaskList {
        try JSONDecoder().decode(RelayTaskList.self, from: JSONEncoder().encode(try await request("list")))
    }
    public func save(_ task: RelayTask, creating: Bool) async throws {
        // Only editable fields: never write server-derived flags, spawn or results.
        var body: [String: JSONValue] = ["title": .string(task.title), "notes": .string(task.notes),
            "status": .string(task.status), "due_at": task.due_at.map(JSONValue.string) ?? .null,
            "owner_kind": task.owner_kind.map(JSONValue.string) ?? .null,
            "owner_agent_id": task.owner_agent_id.map(JSONValue.string) ?? .null,
            "owner_agent_name": task.owner_agent_name.map(JSONValue.string) ?? .null,
            "owner_user_id": task.owner_user_id.map(JSONValue.string) ?? .null]
        if !creating { body["revision"] = .number(Double(task.revision)) }
        _ = try await request(creating ? "create" : "update", id: creating ? nil : task.id, body: .object(body))
    }
    public func targets() async throws -> [RelayTaskTarget] {
        struct Targets: Decodable { var targets: [RelayTaskTarget] }
        return try JSONDecoder().decode(Targets.self, from: JSONEncoder().encode(try await request("targets"))).targets.filter(\.isEligible)
    }
    public func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) async throws {
        guard !task.owned, target.isEligible, target.supportedHarnesses.contains(cli) else { throw RelayTasksError.invalidTarget }
        _ = try await request("spawn", id: task.id, body: .object(["target_node": .string(target.node_id), "cli": .string(cli)]))
    }
}
public enum RelayTasksError: Error, LocalizedError {
    case invalidTarget, conflict
    public var errorDescription: String? {
        switch self {
        case .invalidTarget: return "Choose an allowed machine and a supported harness for an unassigned task."
        case .conflict: return "This task changed. Refresh Tasks and reopen it before saving."
        }
    }
}

/// Explicit preview/test client. Production never falls back to fixtures.
public actor FixtureRelayTasksClient: RelayTasksClient {
    var tasks: [RelayTask]
    public init(tasks: [RelayTask]) { self.tasks = tasks }
    public func list() -> RelayTaskList { RelayTaskList(owned: tasks.filter(\.owned), unassigned: tasks.filter { !$0.owned }) }
    public func save(_ task: RelayTask, creating: Bool) throws {
        if creating { tasks.append(task); return }
        guard let index = tasks.firstIndex(where: { $0.id == task.id }), tasks[index].revision == task.revision else { throw RelayTasksError.conflict }
        tasks[index] = task; tasks[index].revision += 1
    }
    public func targets() -> [RelayTaskTarget] {
        [RelayTaskTarget(node_id: "example-machine", name: "Example machine", allowed: true, harnesses: ["codex", "claude"])]
    }
    public func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) throws {
        guard !task.owned, target.isEligible, target.supportedHarnesses.contains(cli),
              let index = tasks.firstIndex(where: { $0.id == task.id }), !tasks[index].owned else { throw RelayTasksError.invalidTarget }
        tasks[index].owner_kind = "agent"; tasks[index].owner_agent_name = "example-worker"
        tasks[index].status = "in_progress"; tasks[index].revision += 1
    }
}
