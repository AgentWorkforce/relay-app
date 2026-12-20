import Foundation

/// Reads only the server-filtered tree; never consults roster metadata or requester hints.
/// A traversal is published atomically after every page has decoded and validated.
enum TaskTreeReader {
    static let contract = "relay-tasks-tree/1"
    static let maxPages = 20

    private struct Page: Decodable {
        let contract: String
        let workspace_id: String
        let as_of: String
        let visibility: String
        let next_cursor: String?
        let truncated: Bool
        let managers: [TaskTreeManager]
        let unmanaged: [TaskTreeNode]
        let settled: [TaskTreeNode]
    }

    struct Unreadable: Error {}

    static func path(workspaceID: String, cursor: String?) throws -> String {
        guard UUID(uuidString: workspaceID) != nil else { throw Unreadable() }
        var components = URLComponents()
        components.path = "/workspaces/\(workspaceID)/tasks/tree"
        components.queryItems = [URLQueryItem(name: "include", value: "active,settled")]
        if let cursor { components.queryItems?.append(URLQueryItem(name: "cursor", value: cursor)) }
        guard let path = components.string else { throw Unreadable() }
        return path.replacingOccurrences(of: "+", with: "%2B")
    }

    static func read(workspaceID: String, fetch: (String?) async throws -> Data) async -> TaskTreeAnswer {
        var restarted = false
        traversal: while true {
            var managers: [TaskTreeManager] = []
            var unmanaged: [TaskTreeNode] = []
            var settled: [TaskTreeNode] = []
            var cursor: String?
            var cursors = Set<String>()
            var taskIDs = Set<String>()
            var managerIDs = Set<String>()
            var snapshot: String?
            var visibility = "checked"
            do {
                for _ in 0..<maxPages {
                    try Task.checkCancellation()
                    let data: Data
                    do { data = try await fetch(cursor) }
                    catch let error as RelayAPIError where cursor != nil && !restarted &&
                        (error.status == 400 || error.status == 409) {
                        restarted = true
                        continue traversal
                    }
                    // Strict structural validation precedes the permissive Desktop DTO decoder.
                    let raw = try JSONSerialization.jsonObject(with: data) as? JSONObject
                    guard var raw, raw["contract"] as? String == contract else {
                        return unavailable("This Agent Relay server does not offer the task tree yet.")
                    }
                    try validate(raw)
                    liftAddresses(&raw)
                    let page = try JSONDecoder().decode(Page.self, from: JSONSerialization.data(withJSONObject: raw))
                    guard page.workspace_id == workspaceID,
                          snapshot == nil || snapshot == page.as_of,
                          ["checked", "unavailable"].contains(page.visibility),
                          page.truncated == (page.next_cursor != nil),
                          page.next_cursor != "" else { throw Unreadable() }
                    snapshot = page.as_of
                    if page.visibility == "unavailable" { visibility = "unavailable" }
                    func check(_ nodes: [TaskTreeNode]) throws {
                        for node in nodes {
                            guard taskIDs.insert(node.id).inserted else { throw Unreadable() }
                            try check(node.children)
                        }
                    }
                    for manager in page.managers {
                        guard managerIDs.insert(manager.agentId).inserted else { throw Unreadable() }
                        try check(manager.tasks)
                    }
                    try check(page.unmanaged)
                    try check(page.settled)
                    managers += page.managers
                    unmanaged += page.unmanaged
                    settled += page.settled
                    guard let next = page.next_cursor else {
                        return TaskTreeAnswer(managers: managers, outcome: .ok, settled: settled,
                                              source: "workspace", unmanaged: unmanaged, visibility: visibility)
                    }
                    guard cursors.insert(next).inserted else { throw Unreadable() }
                    cursor = next
                }
                return unavailable("Too many pages of tasks.")
            } catch let error as RelayAPIError where error.status == 401 || error.status == 403 {
                return TaskTreeAnswer(managers: [], outcome: .denied, settled: [], unmanaged: [])
            } catch {
                return unavailable("Agent Relay returned an unreadable task tree. Try again.")
            }
        }
    }

    static func unavailable(_ reason: String) -> TaskTreeAnswer {
        TaskTreeAnswer(managers: [], outcome: .unavailable, reason: reason, settled: [], unmanaged: [])
    }

    private static func liftAddresses(_ raw: inout JSONObject) {
        func nodes(_ value: Any?) -> [JSONObject] {
            (value as? [JSONObject] ?? []).map { node in
                var node = node
                if let ref = node["agentRef"] as? JSONObject,
                   let address = ref["relayAddress"] as? String, !address.isEmpty {
                    node["owner_address"] = address
                }
                node["children"] = nodes(node["children"])
                return node
            }
        }
        raw["managers"] = (raw["managers"] as? [JSONObject] ?? []).map { manager in
            var manager = manager
            manager["tasks"] = nodes(manager["tasks"])
            return manager
        }
        raw["unmanaged"] = nodes(raw["unmanaged"])
        raw["settled"] = nodes(raw["settled"])
    }

    /// Missing or malformed nodes invalidate the entire traversal, including earlier pages.
    /// Unknown fields (including requester hints) are ignored, never used as ancestry.
    private static func validate(_ raw: JSONObject) throws {
        func nonempty(_ value: Any?) -> Bool {
            guard let value = value as? String else { return false }
            return !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        func nodes(_ value: Any?, depth: Int = 0) throws {
            guard depth < 100, let rows = value as? [JSONObject] else { throw Unreadable() }
            for row in rows {
                guard nonempty(row["id"]), nonempty(row["title"]),
                      let status = row["status"] as? String,
                      ["todo", "in_progress", "settled"].contains(status) else { throw Unreadable() }
                try nodes(row["children"], depth: depth + 1)
            }
        }
        guard let managers = raw["managers"] as? [JSONObject] else { throw Unreadable() }
        for manager in managers {
            guard nonempty(manager["agent_id"]), nonempty(manager["agent_name"]) else { throw Unreadable() }
            try nodes(manager["tasks"])
        }
        try nodes(raw["unmanaged"])
        try nodes(raw["settled"])
    }
}
