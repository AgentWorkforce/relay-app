import Foundation

// Persistent-agent DM threads (relay #2463, v1 contract).
//
// A top-level DM message has no `thread_id`. A thread reply carries
// `thread_id` = the root message's ID and `reply_to_message_id` = the message
// it answers (its immediate parent). A reply to a reply keeps the original
// root. A DM conversation ID is never a thread root.
//
// Wire assumptions, pending confirmation by the Relaycast and Cloud owners:
// - `GET /v1/dm/:conversation/messages` returns mixed history. Roots may carry
//   `reply_count` and `last_reply_at`; replies carry `thread_id`.
// - `GET /v1/messages/:root/replies` returns `{ parent, replies[] }`, replies
//   oldest first.
// - `POST /v1/messages/:parent/replies` takes `{ text, thread_id, reply_to }`;
//   Relaycast resolves the root from the parent and checks DM membership.
//
// Only an explicit `thread_id` makes a message a thread reply. A message with
// only `reply_to_message_id` (an answer-only reply) stays in the main list.

/// Snowflake IDs are decimal text of varying width: compare numerically.
enum SnowflakeOrder {
    static func precedes(_ lhs: String, _ rhs: String) -> Bool {
        lhs.count != rhs.count ? lhs.count < rhs.count : lhs < rhs
    }
}

enum DMThreadDates {
    static func parse(_ value: Any?) -> Date? {
        guard let text = value as? String, !text.isEmpty else { return nil }
        return (try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(text))
            ?? (try? Date.ISO8601FormatStyle().parse(text))
    }
    static func format(_ date: Date) -> String {
        Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(date)
    }
}

/// The thread fields of one message payload.
struct DMThreadFields: Equatable {
    /// The canonical thread root; nil for a top-level message.
    var threadID: String?
    /// The message this one answers, when any.
    var replyToMessageID: String?
    /// The server's reply count, on roots; nil when the payload has none.
    var replyCount: Int?
    var lastReplyAt: Date?

    init(threadID: String? = nil, replyToMessageID: String? = nil, replyCount: Int? = nil, lastReplyAt: Date? = nil) {
        self.threadID = threadID
        self.replyToMessageID = replyToMessageID
        self.replyCount = replyCount
        self.lastReplyAt = lastReplyAt
    }

    init(_ data: JSONObject) {
        func nonEmpty(_ value: Any?) -> String? {
            guard let text = value as? String, !text.isEmpty else { return nil }
            return text
        }
        let id = nonEmpty(data["id"])
        // A message is never its own root.
        let thread = nonEmpty(data["thread_id"])
        threadID = thread == id ? nil : thread
        replyToMessageID = nonEmpty(data["reply_to_message_id"]) ?? nonEmpty(data["reply_to"])
        replyCount = (data["reply_count"] as? NSNumber)?.intValue
        lastReplyAt = DMThreadDates.parse(data["last_reply_at"])
    }
}

enum DMThreads {
    /// The root a reply to `parent` belongs to:
    /// `message.thread_id ?? parent.thread_id ?? parent.id`.
    static func canonicalRoot(explicitThreadID: String? = nil, parentID: String, parentThreadID: String?) -> String {
        if let explicitThreadID, !explicitThreadID.isEmpty { return explicitThreadID }
        if let parentThreadID, !parentThreadID.isEmpty { return parentThreadID }
        return parentID
    }

    /// The main list: every message that is not a thread reply.
    static func topLevel(_ messages: [RelayMessage]) -> [RelayMessage] {
        messages.filter { $0.thread.threadID == nil }
    }

    /// Orders a thread's replies oldest first; the server's ID order breaks
    /// equal times.
    static func ordered(_ replies: [RelayMessage]) -> [RelayMessage] {
        var seen = Set<String>()
        let unique = replies.filter { seen.insert($0.id).inserted }
        return unique.sorted { lhs, rhs in
            switch (lhs.createdAt, rhs.createdAt) {
            case let (l?, r?) where l != r: return l < r
            default: return SnowflakeOrder.precedes(lhs.id, rhs.id)
            }
        }
    }
}

/// A reply's identity in its root's summary.
struct DMThreadReplyStamp: Equatable {
    let id: String
    let createdAt: Date?
    let mine: Bool
}

/// What a root's chip shows.
struct DMThreadSummary: Equatable {
    var replyCount: Int
    var lastReplyAt: Date?
    /// Whether the newest known reply is the signed-in person's own.
    var lastReplyMine: Bool
}

/// Root summaries for one conversation: the server's counts merged with the
/// replies this device has seen in history pages, thread reads and realtime
/// deliveries. A reply is counted once, whichever way it arrived.
struct DMThreadIndex: Equatable {
    struct ServerSummary: Equatable {
        let count: Int
        let lastAt: Date?
    }
    private(set) var server: [String: ServerSummary] = [:]
    private(set) var seen: [String: [String: DMThreadReplyStamp]] = [:]

    mutating func ingest(_ messages: [RelayMessage]) {
        for message in messages {
            if let root = message.thread.threadID {
                note(reply: message, root: root)
            } else if let count = message.thread.replyCount {
                server[message.id] = ServerSummary(count: count, lastAt: message.thread.lastReplyAt)
            }
        }
    }

    /// A reply from any source: history, a thread read or a realtime event.
    mutating func note(reply: RelayMessage, root: String) {
        guard reply.hasServerID, reply.id != root else { return }
        seen[root, default: [:]][reply.id] = DMThreadReplyStamp(id: reply.id, createdAt: reply.createdAt, mine: reply.mine)
    }

    /// A thread read's root: its count is the server's authoritative one.
    mutating func noteRoot(id: String, replyCount: Int?, lastReplyAt: Date?) {
        guard let replyCount else { return }
        server[id] = ServerSummary(count: replyCount, lastAt: lastReplyAt ?? server[id]?.lastAt)
    }

    func summary(for root: String) -> DMThreadSummary? {
        let replies = seen[root]?.values.map { $0 } ?? []
        let serverEntry = server[root]
        let count = max(serverEntry?.count ?? 0, replies.count)
        guard count > 0 else { return nil }
        let newestSeen = replies.max { lhs, rhs in
            switch (lhs.createdAt, rhs.createdAt) {
            case let (l?, r?) where l != r: return l < r
            default: return SnowflakeOrder.precedes(lhs.id, rhs.id)
            }
        }
        let seenAt = newestSeen?.createdAt
        let lastAt = [seenAt, serverEntry?.lastAt].compactMap { $0 }.max()
        // The server may know a newer reply than any seen here; it is not
        // known to be the person's own.
        let serverNewer = (serverEntry?.lastAt).map { at in seenAt.map { at > $0 } ?? true } ?? false
        return DMThreadSummary(replyCount: count, lastReplyAt: lastAt,
                               lastReplyMine: !serverNewer && (newestSeen?.mine ?? false))
    }

    var roots: [String] { Array(Set(server.keys).union(seen.keys)) }
}

/// Per-thread read state, by root, kept on this device for each workspace
/// and signed-in person. A thread is unread when its newest reply is newer
/// than the last time the person read it and is not their own. A thread
/// never read here counts from the first time this device saw its
/// conversation, so existing threads do not all show as unread at once.
struct DMThreadReadState: Equatable {
    static let capacity = 500
    private(set) var readAt: [String: Date] = [:]
    private(set) var baselines: [String: Date] = [:]

    init(readAt: [String: Date] = [:], baselines: [String: Date] = [:]) {
        self.readAt = readAt
        self.baselines = baselines
    }

    /// Records when this device first saw `conversationID`'s threads.
    mutating func noteConversationSeen(_ conversationID: String, at now: Date = Date()) {
        if baselines[conversationID] == nil { baselines[conversationID] = now }
    }

    func isUnread(root: String, conversationID: String, summary: DMThreadSummary?) -> Bool {
        guard let summary, summary.replyCount > 0, !summary.lastReplyMine,
              let lastReplyAt = summary.lastReplyAt else { return false }
        guard let since = readAt[root] ?? baselines[conversationID] else { return false }
        return lastReplyAt > since
    }

    /// Marks `root` read up to `through` (its newest reply's time).
    mutating func markRead(root: String, through: Date?) {
        let at = through ?? Date()
        if let current = readAt[root], current >= at { return }
        readAt[root] = at
        if readAt.count > Self.capacity, let oldest = readAt.min(by: { $0.value < $1.value })?.key {
            readAt.removeValue(forKey: oldest)
        }
    }

    // MARK: Storage

    static func storageKey(workspace: String, person: String) -> String {
        "relay.mobileThreadRead.\(workspace).\(person)"
    }

    static func load(from defaults: UserDefaults, key: String) -> DMThreadReadState {
        func dates(_ value: Any?) -> [String: Date] {
            ((value as? [String: String]) ?? [:]).compactMapValues { DMThreadDates.parse($0) }
        }
        return DMThreadReadState(readAt: dates(defaults.object(forKey: key + ".read")),
                                 baselines: dates(defaults.object(forKey: key + ".baseline")))
    }

    func save(to defaults: UserDefaults, key: String) {
        defaults.set(readAt.mapValues(DMThreadDates.format), forKey: key + ".read")
        defaults.set(baselines.mapValues(DMThreadDates.format), forKey: key + ".baseline")
    }
}

/// A reply the composer sends inside a thread.
struct DMThreadReplyRequest: Equatable {
    enum Problem: Error, Equatable {
        case emptyText
        /// The parent is not the root or one of its replies.
        case parentOutsideThread
    }

    let root: String
    let parent: String
    let text: String

    /// `parent` is the message the person answers: the root, or a reply in
    /// the root's thread. `parentThreadID` is that message's own thread ID.
    static func make(text: String, root: String, parent: String, parentThreadID: String?) -> Result<DMThreadReplyRequest, Problem> {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return .failure(.emptyText) }
        let canonical = DMThreads.canonicalRoot(parentID: parent, parentThreadID: parentThreadID)
        guard canonical == root else { return .failure(.parentOutsideThread) }
        return .success(DMThreadReplyRequest(root: root, parent: parent, text: trimmed))
    }

    var path: String {
        let allowed = CharacterSet.urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))
        return "/messages/\(parent.addingPercentEncoding(withAllowedCharacters: allowed) ?? parent)/replies"
    }

    var body: JSONObject { ["text": text, "thread_id": root, "reply_to": parent] }
}

/// A realtime thread reply, from an APNs payload or a stream event.
struct DMThreadEvent: Equatable {
    let conversationID: String
    let messageID: String?
    let threadID: String
    let replyToMessageID: String?

    init?(_ info: [AnyHashable: Any]) {
        func value(_ key: String) -> String? {
            guard let text = info[key] as? String, !text.isEmpty else { return nil }
            return text
        }
        guard let conversation = value("conversation_id"), let thread = value("thread_id"),
              thread != conversation else { return nil }
        conversationID = conversation
        threadID = thread
        messageID = value("message_id")
        replyToMessageID = value("reply_to_message_id") ?? value("reply_to")
    }

    init(conversationID: String, messageID: String?, threadID: String, replyToMessageID: String?) {
        self.conversationID = conversationID
        self.messageID = messageID
        self.threadID = threadID
        self.replyToMessageID = replyToMessageID
    }
}

/// The thread on screen: its root and replies, oldest first.
struct DMOpenThread: Identifiable {
    /// The DM it belongs to, and the conversation row's agent ID.
    let conversationID: String
    let agentID: String
    let rootID: String
    var root: RelayMessage?
    var replies: [RelayMessage] = []
    var loaded = false
    var failed = false
    /// The message the composer answers; the root until a reply is picked.
    var replyTargetID: String?

    var id: String { "\(conversationID)|\(rootID)" }

    /// The composer's parent: the picked reply, or the root.
    var replyTarget: RelayMessage? {
        if let replyTargetID, let reply = replies.first(where: { $0.id == replyTargetID }) { return reply }
        return root
    }

    /// Adds replies from a thread read, a send or a realtime delivery. A
    /// reply of another root is ignored.
    mutating func merge(_ incoming: [RelayMessage]) {
        let belonging = incoming.filter { $0.thread.threadID == rootID && $0.id != rootID }
        replies = DMThreads.ordered(replies + belonging)
    }

    var newestReplyAt: Date? { replies.compactMap(\.createdAt).max() }
}
