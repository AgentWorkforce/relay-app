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
    public var spawn_state: String?
    public var result_summary: String?
    public var result_url: String?
    public var revision: Int = 1
    public var overdue: Bool = false
    public var due_today: Bool = false
    public var owned: Bool { owner_kind != nil }
    public func hasSameOwner(as other: RelayTask) -> Bool {
        guard owner_kind == other.owner_kind else { return false }
        switch owner_kind {
        case "person": return owner_user_id == other.owner_user_id
        case "agent":
            if let id = owner_agent_id, let otherID = other.owner_agent_id { return id == otherID }
            return owner_agent_name == other.owner_agent_name
        default: return true
        }
    }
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
    public var target_node: String
    public var name: String
    public var allowed: Bool
    public var harnesses: [String]
    public var machine: String? = nil
    public var id: String { target_node }
    public var isEligible: Bool {
        allowed && ![target_node, name, machine ?? ""].contains { $0.lowercased().hasPrefix("ip-10-") || $0.lowercased().hasPrefix("ec2-") || $0.lowercased().contains(".ec2.") }
    }
    public var supportedHarnesses: [String] { harnesses.filter { ["codex", "claude"].contains($0) } }
}

public protocol RelayTasksClient: Sendable {
    func list() async throws -> RelayTaskList
    func save(_ task: RelayTask, creating: Bool, ownerChanged: Bool) async throws
    func targets() async throws -> [RelayTaskTarget]
    func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) async throws
}

public extension RelayTasksClient {
    func save(_ task: RelayTask, creating: Bool) async throws {
        try await save(task, creating: creating, ownerChanged: false)
    }
}

public struct CoreRelayTasksClient: RelayTasksClient {
    let core: CoreClient
    let workspaceID: String
    public init(core: CoreClient, workspaceID: String) { self.core = core; self.workspaceID = workspaceID }
    private func request(_ operation: String, id: String? = nil, body: JSONValue? = nil) async throws -> JSONValue {
        try await core.tasksRequest(TasksRequestParams(body: body, operation: operation, taskId: id, timezone: TimeZone.current.identifier, workspaceId: workspaceID))
    }
    public func list() async throws -> RelayTaskList {
        let listed = try decode(RelayTaskList.self, await request("list"))
        var tasks = listed.owned + listed.unassigned
        // GET refreshes the linked launch for its originating connection.
        for index in tasks.indices where tasks[index].spawn_id != nil && tasks[index].status != "done" {
            guard ["reserved", "accepted", "unknown", "ready", "releasing"].contains(tasks[index].spawn_state ?? "unknown") else { continue }
            struct TaskResponse: Decodable { var task: RelayTask }
            if let value = try? await request("get", id: tasks[index].id),
               let refreshed = try? decode(TaskResponse.self, value) { tasks[index] = refreshed.task }
        }
        return RelayTaskList(owned: tasks.filter(\.owned), unassigned: tasks.filter { !$0.owned })
    }
    private func decode<T: Decodable>(_ type: T.Type, _ value: JSONValue) throws -> T {
        try JSONDecoder().decode(type, from: JSONEncoder().encode(value))
    }
    public func save(_ task: RelayTask, creating: Bool, ownerChanged: Bool) async throws {
        // Only editable fields: never write server-derived flags, spawn or results.
        var body: [String: JSONValue] = ["title": .string(task.title), "notes": .string(task.notes),
            "status": .string(task.status), "due_at": task.due_at.map(JSONValue.string) ?? .null]
        // Supplying owner marks a manual reassignment on the server, even if
        // unchanged. Ordinary edits must preserve the launch's ownership link.
        if creating || ownerChanged {
            let owner: JSONValue
            switch task.owner_kind {
            case nil: owner = .null
            case "person":
                guard let id = task.owner_user_id else { throw RelayTasksError.invalidOwner }
                owner = .object(["kind": .string("person"), "user_id": .string(id)])
            case "agent":
                guard let name = task.owner_agent_name else { throw RelayTasksError.invalidOwner }
                var fields: [String: JSONValue] = ["kind": .string("agent"), "agent_name": .string(name)]
                if let id = task.owner_agent_id { fields["agent_id"] = .string(id) }
                owner = .object(fields)
            default: throw RelayTasksError.invalidOwner
            }
            body["owner"] = owner
        }
        if !creating { body["revision"] = .number(Double(task.revision)) }
        _ = try await request(creating ? "create" : "update", id: creating ? nil : task.id, body: .object(body))
    }
    public func targets() async throws -> [RelayTaskTarget] {
        struct Targets: Decodable { var targets: [RelayTaskTarget] }
        return try JSONDecoder().decode(Targets.self, from: JSONEncoder().encode(try await request("targets"))).targets.filter(\.isEligible)
    }
    public func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) async throws {
        guard !task.owned, task.status != "done", task.spawn_id == nil,
              target.isEligible, target.supportedHarnesses.contains(cli) else { throw RelayTasksError.invalidTarget }
        let response = try await request("spawn", id: task.id, body: .object(["target_node": .string(target.target_node), "cli": .string(cli)]))
        struct Receipt: Decodable { var status: String; var error: JSONValue? }
        struct SpawnResponse: Decodable { var spawn: Receipt }
        let receipt = try decode(SpawnResponse.self, response).spawn
        if receipt.status == "failed" {
            var message = "The agent launch failed. Check its existing receipt before retrying."
            if let value = receipt.error, case let .object(error) = value,
               let detail = error["message"], case let .string(text) = detail { message = text }
            throw RelayTasksError.spawnFailed(message)
        }

    }
}
public enum RelayTasksError: Error, LocalizedError {
    case invalidTarget, invalidOwner, conflict, spawnFailed(String)
    public var errorDescription: String? {
        switch self {
        case .invalidTarget: return "Choose an allowed machine and a supported harness for an unassigned task."
        case .invalidOwner: return "Choose a workspace owner."
        case .spawnFailed(let message): return message
        case .conflict: return "This task changed. Refresh Tasks and reopen it before saving."
        }
    }
}

/// Explicit preview/test client. Production never falls back to fixtures.
public actor FixtureRelayTasksClient: RelayTasksClient {
    var tasks: [RelayTask]
    public init(tasks: [RelayTask]) { self.tasks = tasks }
    public func list() -> RelayTaskList { RelayTaskList(owned: tasks.filter(\.owned), unassigned: tasks.filter { !$0.owned }) }
    public func save(_ task: RelayTask, creating: Bool, ownerChanged: Bool) throws {
        if creating { tasks.append(task); return }
        guard let index = tasks.firstIndex(where: { $0.id == task.id }), tasks[index].revision == task.revision else { throw RelayTasksError.conflict }
        tasks[index] = task; tasks[index].revision += 1
    }
    public func targets() -> [RelayTaskTarget] {
        [RelayTaskTarget(target_node: "example-machine", name: "Example machine", allowed: true, harnesses: ["codex", "claude"])]
    }
    public func spawn(_ task: RelayTask, target: RelayTaskTarget, cli: String) throws {
        guard !task.owned, task.status != "done", task.spawn_id == nil, target.isEligible, target.supportedHarnesses.contains(cli),
              let index = tasks.firstIndex(where: { $0.id == task.id }), !tasks[index].owned else { throw RelayTasksError.invalidTarget }
        tasks[index].owner_kind = "agent"; tasks[index].owner_agent_name = "example-worker"
        tasks[index].status = "in_progress"; tasks[index].revision += 1
        tasks[index].spawn_id = "fixture-" + task.id; tasks[index].spawn_state = "accepted"
    }
}

/// Calendar dates stay dates when a title or owner is edited.
public enum RelayTaskDueDate {
    public static func string(_ date: Date, dateOnly: Bool, timeZone: TimeZone = .current) -> String {
        guard dateOnly else { return ISO8601DateFormatter().string(from: date) }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = timeZone; formatter.dateFormat = "yyyy-MM-dd"
        return formatter.string(from: date)
    }
}
