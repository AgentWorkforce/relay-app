import Foundation

/// Relaycast uses snake_case; older Control/desktop projections use camelCase
/// or reply_to. A thread id is a message root, never a DM conversation id.
struct MessageThreadMetadata: Equatable {
    var rootID: String?
    var replyCount: Int = 0
    var participants: [String] = []
    var lastReplyAt: Date?

    init(_ data: JSONObject = [:], messageID: String = "") {
        rootID = Self.firstString(data, ["thread_id", "threadId", "parent_id", "parentId", "reply_to", "replyTo"])
        if rootID == messageID { rootID = nil }
        replyCount = ["thread_reply_count", "threadReplyCount", "reply_count", "replyCount"].compactMap {
            (data[$0] as? NSNumber)?.intValue ?? (data[$0] as? String).flatMap(Int.init)
        }.map { max(0, $0) }.max() ?? 0
        let raw = data["thread_participants"] ?? data["threadParticipants"]
        participants = (raw as? [Any] ?? []).compactMap { value in
            if let name = value as? String { return name.isEmpty ? nil : name }
            return (value as? JSONObject).flatMap { Self.firstString($0, ["agent_name", "agentName", "name", "agent_id", "agentId"]) }
        }
        lastReplyAt = Self.firstString(data, ["last_reply_at", "lastReplyAt"]).flatMap(SessionEventPage.date)
    }

    private static func firstString(_ data: JSONObject, _ keys: [String]) -> String? {
        keys.compactMap { data[$0] as? String }.first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    }
}

/// The credential context of the authorized surface that opened the thread.
/// A refused person read never falls back to the workspace key.
enum MessageThreadReadContext: String {
    case conversation
    case sharedLog
}

struct RelayMessageThread {
    var parent: RelayMessage
    var replies: [RelayMessage]
}

enum MessageThreads {
    /// Replies whose root is outside the loaded window stay visible as a
    /// "View thread" entry, so paging cannot silently lose a conversation.
    static func timeline(_ messages: [RelayMessage], otherRootIDs: Set<String> = []) -> [RelayMessage] {
        let roots = Set(messages.map(\.id)).union(otherRootIDs)
        var seen = Set<String>()
        return messages.filter { message in
            seen.insert(message.id).inserted && (message.thread.rootID.map { !roots.contains($0) } ?? true)
        }
    }

    static func replyCount(for message: RelayMessage, in messages: [RelayMessage]) -> Int {
        max(message.thread.replyCount, Set(messages.filter { $0.thread.rootID == message.id }.map(\.id)).count)
    }

    static func applying(_ threads: [String: RelayMessageThread], to log: AgentRelayLog) -> AgentRelayLog {
        var log = log
        for thread in threads.values {
            if var root = log.messages[thread.parent.id] {
                root.thread.replyCount = max(root.thread.replyCount, thread.parent.thread.replyCount, thread.replies.count)
                log.messages[root.id] = root
            }
            for reply in thread.replies {
                if var row = log.messages[reply.id] {
                    row.thread.rootID = thread.parent.id
                    log.messages[row.id] = row
                }
            }
        }
        return log
    }

    /// Retain metadata learned from the thread endpoint when an older DM
    /// history projection omits it on its next poll.
    static func applying(_ threads: [String: RelayMessageThread], to messages: [RelayMessage]) -> [RelayMessage] {
        let replies = Dictionary(threads.values.flatMap { thread in thread.replies.map { ($0.id, thread.parent.id) } },
                                 uniquingKeysWith: { first, _ in first })
        return messages.map { message in
            var message = message
            if let root = replies[message.id] { message.thread.rootID = root }
            if let thread = threads[message.id] {
                message.thread.replyCount = max(message.thread.replyCount, thread.parent.thread.replyCount, thread.replies.count)
                message.thread.lastReplyAt = thread.replies.last?.createdAt ?? message.thread.lastReplyAt
            }
            return message
        }
    }
}

@MainActor
enum MessageThreadReader {
    static let pageSize = 100

    static func path(_ id: String, after: String? = nil) -> String? {
        guard let id = AgentRelayLogReader.component(id) else { return nil }
        let suffix = after.flatMap(AgentRelayLogReader.component).map { "?limit=\(pageSize)&after=\($0)" } ?? ""
        return "/messages/\(id)/replies" + suffix
    }

    /// The endpoint orders replies ascending. Walk forward with `after`,
    /// including an extra read after a full page, and refuse repeated cursors.
    static func read(messageID: String, fetch: (String) async throws -> Any) async throws -> RelayMessageThread {
        var root = messageID
        var visited = Set<String>()
        var parent: RelayMessage?
        var replies: [String: RelayMessage] = [:]
        var after: String?
        var cursors = Set<String>()
        while true {
            try Task.checkCancellation()
            guard let base = path(root), after != nil || visited.insert(root).inserted else { throw invalidPage() }
            let route = after == nil ? base + "?limit=\(pageSize)" : path(root, after: after)!
            guard let data = try await fetch(route) as? JSONObject,
                  let rawParent = data["parent"] as? JSONObject,
                  let page = data["replies"] as? [JSONObject] else { throw invalidPage() }
            let decodedParent = RelayMessage(rawParent, index: 0)
            guard decodedParent.hasServerID, decodedParent.id == root else { throw invalidPage() }
            if let canonical = decodedParent.thread.rootID {
                // Opening an orphan reply must show its original parent and siblings.
                root = canonical
                parent = nil; replies = [:]; after = nil; cursors = []
                continue
            }
            parent = decodedParent
            for (index, raw) in page.enumerated() {
                var message = RelayMessage(raw, index: index)
                guard message.hasServerID, message.id != root,
                      message.thread.rootID == nil || message.thread.rootID == root else { throw invalidPage() }
                message.thread.rootID = root
                replies[message.id] = message
            }
            if page.count < pageSize { break }
            guard let next = page.last?["id"] as? String, cursors.insert(next).inserted else { throw invalidPage() }
            after = next
        }
        guard var parent else { throw invalidPage() }
        let ordered = replies.values.sorted {
            let left = $0.createdAt ?? .distantPast, right = $1.createdAt ?? .distantPast
            if left != right { return left < right }
            return ($0.id.count, $0.id) < ($1.id.count, $1.id)
        }
        parent.thread.replyCount = max(parent.thread.replyCount, ordered.count)
        parent.thread.lastReplyAt = ordered.last?.createdAt ?? parent.thread.lastReplyAt
        return RelayMessageThread(parent: parent, replies: ordered)
    }

    private static func invalidPage() -> RelayAPIError {
        RelayAPIError(message: "This thread could not be read. Try again.")
    }
}
