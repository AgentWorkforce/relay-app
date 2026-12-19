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

    /// A thread ID equal to the DM's own conversation ID (an older writer's
    /// conversation identity) is not a thread: the message is top level.
    static func normalized(_ messages: [RelayMessage], conversationID: String) -> [RelayMessage] {
        messages.map { message in
            guard message.thread.threadID == conversationID else { return message }
            var fixed = message
            fixed.thread.threadID = nil
            return fixed
        }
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

/// How a DM's history is read. Relaycast pages mix roots and thread
/// replies, so a page of new replies alone would push the roots, and their
/// chips, out of the main list. Older pages are read until the main list
/// has `minimumTopLevel` messages, the history ends, or `maxPages` pages
/// have been read; then the root of every loaded reply that is still
/// missing is read on its own (at most `maxRootReads`), however old it is.
enum DMHistoryPaging {
    static let pageSize = 100
    static let maxPages = 10
    static let minimumTopLevel = 50
    static let maxRootReads = 20

    /// `loaded` is every message read so far; `lastPageCount` the size of
    /// the newest-read (oldest) page.
    static func needsOlderPage(loaded: [RelayMessage], lastPageCount: Int, pagesRead: Int) -> Bool {
        guard lastPageCount >= pageSize, pagesRead < maxPages else { return false }
        return DMThreads.topLevel(loaded).count < minimumTopLevel
    }

    /// Roots of loaded replies that are not loaded themselves, newest
    /// reply's root first.
    static func missingRoots(in loaded: [RelayMessage]) -> [String] {
        let ids = Set(loaded.map(\.id))
        var seen = Set<String>()
        return loaded.reversed().compactMap { message in
            guard let root = message.thread.threadID, !ids.contains(root), seen.insert(root).inserted else { return nil }
            return root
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
    /// Reads kept. Past this the oldest is dropped and `evictedThrough`
    /// rises: a thread with no read of its own counts as read up to there.
    /// That can hide an old unread thread, never show a read one as unread;
    /// at this size it only happens after thousands of thread reads.
    static let capacity = 2_000
    private(set) var readAt: [String: Date] = [:]
    private(set) var baselines: [String: Date] = [:]
    /// The newest read dropped to keep within `capacity`: a thread without
    /// its own read counts as read up to here, so dropping a read never
    /// brings an unread dot back.
    private(set) var evictedThrough: Date?

    init(readAt: [String: Date] = [:], baselines: [String: Date] = [:], evictedThrough: Date? = nil) {
        self.readAt = readAt
        self.baselines = baselines
        self.evictedThrough = evictedThrough
    }

    /// Records when this device first saw `conversationID`'s threads.
    mutating func noteConversationSeen(_ conversationID: String, at now: Date = Date()) {
        if baselines[conversationID] == nil { baselines[conversationID] = now }
    }

    func isUnread(root: String, conversationID: String, summary: DMThreadSummary?) -> Bool {
        guard let summary, summary.replyCount > 0, !summary.lastReplyMine,
              let lastReplyAt = summary.lastReplyAt else { return false }
        let fallback = [baselines[conversationID], evictedThrough].compactMap { $0 }.max()
        guard let since = readAt[root] ?? fallback else { return false }
        // Times from payloads have millisecond precision.
        return lastReplyAt.timeIntervalSince(since) > 0.001
    }

    /// Marks `root` read up to `through` (its newest reply's time).
    mutating func markRead(root: String, through: Date?) {
        let at = through ?? Date()
        if let current = readAt[root], current >= at { return }
        readAt[root] = at
        if readAt.count > Self.capacity, let oldest = readAt.min(by: { $0.value < $1.value }) {
            readAt.removeValue(forKey: oldest.key)
            evictedThrough = max(evictedThrough ?? oldest.value, oldest.value)
        }
    }

    /// Combines two copies: the newer read of each thread, the earlier
    /// first sight of each conversation.
    mutating func merge(_ other: DMThreadReadState) {
        readAt.merge(other.readAt) { max($0, $1) }
        baselines.merge(other.baselines) { min($0, $1) }
        if let evicted = other.evictedThrough { evictedThrough = max(evictedThrough ?? evicted, evicted) }
        while readAt.count > Self.capacity, let oldest = readAt.min(by: { $0.value < $1.value }) {
            readAt.removeValue(forKey: oldest.key)
            evictedThrough = max(evictedThrough ?? oldest.value, oldest.value)
        }
    }

    // MARK: Storage

    static func storageKey(workspace: String, person: String) -> String {
        "relay.mobileThreadRead.\(workspace).\(person)"
    }

    /// Stored as seconds since 1970, exactly: a formatted time can lose a
    /// fraction of a millisecond and make a read thread look unread.
    static func load(from defaults: UserDefaults, key: String) -> DMThreadReadState {
        func dates(_ value: Any?) -> [String: Date] {
            ((value as? [String: Double]) ?? [:]).mapValues { Date(timeIntervalSince1970: $0) }
        }
        let evicted = (defaults.object(forKey: key + ".evicted") as? Double).map { Date(timeIntervalSince1970: $0) }
        return DMThreadReadState(readAt: dates(defaults.object(forKey: key + ".read")),
                                 baselines: dates(defaults.object(forKey: key + ".baseline")),
                                 evictedThrough: evicted)
    }

    func save(to defaults: UserDefaults, key: String) {
        defaults.set(readAt.mapValues(\.timeIntervalSince1970), forKey: key + ".read")
        defaults.set(baselines.mapValues(\.timeIntervalSince1970), forKey: key + ".baseline")
        if let evictedThrough { defaults.set(evictedThrough.timeIntervalSince1970, forKey: key + ".evicted") }
        else { defaults.removeObject(forKey: key + ".evicted") }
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

/// What a tapped notification opens. A DM push with a usable `thread_id`
/// (relaycast-cloud sends it on thread replies) opens that thread over its
/// DM; any other DM push opens the DM, as before threads.
enum RelayNotificationTarget: Equatable {
    case thread(DMThreadEvent)
    case conversation(String)
    case channel(String)

    init?(_ info: [AnyHashable: Any]) {
        if let conversation = info["conversation_id"] as? String {
            self = DMThreadEvent(info).map(Self.thread) ?? .conversation(conversation)
        } else if let channel = info["channel_name"] as? String {
            self = .channel(channel)
        } else {
            return nil
        }
    }
}

/// The server's per-thread read cursor: `POST /v1/dm/:conversation/threads/:root/read`
/// with `{ message_id }` (relaycast #772). On-device read state stays the
/// source of truth for unread; the cursor is only kept moving so other
/// clients can use it. It is used only after the server shows it: a thread
/// read whose `parent` carries `unread_reply_count`. A server that answers
/// the call with 405, 501 or a code-less / explicit route-level 404 turns it
/// off for the session.
enum DMThreadServerRead {
    enum Support: Equatable { case unknown, supported, unsupported }

    /// Whether a thread read's `parent` shows the cursor.
    static func advertised(by parent: JSONObject) -> Bool {
        parent["unread_reply_count"] is NSNumber
    }

    /// The cursor the server holds for its caller, from a thread read's `parent`.
    static func lastRead(in parent: JSONObject) -> String? {
        guard let id = parent["last_read_reply_id"] as? String, !id.isEmpty else { return nil }
        return id
    }

    static func path(conversationID: String, rootID: String) -> String {
        let allowed = CharacterSet.urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))
        func encoded(_ text: String) -> String { text.addingPercentEncoding(withAllowedCharacters: allowed) ?? text }
        return "/dm/\(encoded(conversationID))/threads/\(encoded(rootID))/read"
    }

    /// The reply to move the cursor to: the newest loaded reply, when it is
    /// past both the server's cursor and the last one sent. Nil when nothing
    /// would move, so a thread is not recounted for nothing.
    static func cursor(replies: [RelayMessage], serverLastRead: String?, lastSent: String?) -> String? {
        guard let newest = replies.filter(\.hasServerID).map(\.id).max(by: SnowflakeOrder.precedes) else { return nil }
        for known in [serverLastRead, lastSent].compactMap({ $0 }) where !SnowflakeOrder.precedes(known, newest) {
            return nil
        }
        return newest
    }

    /// Merge concurrent reads without allowing a stale answer to move back.
    static func newest(_ current: String?, _ incoming: String?) -> String? {
        [current, incoming].compactMap { $0 }.max(by: SnowflakeOrder.precedes)
    }

    /// What a failed call means for the cursor.
    enum Failure: Equatable {
        /// The server has no such route: stop calling it this session.
        case unsupported
        /// The server refused this thread or reply: do not resend this cursor.
        case refused
        /// A network, rate-limit or server failure: send again next time.
        case retry
    }

    static func failure(_ error: Error) -> Failure {
        guard let failure = error as? RelayAPIError, let status = failure.status else { return .retry }
        switch status {
        case 405, 501: return .unsupported
        // Unknown structured codes can describe missing entities too. Only
        // a code-less response or an explicit route code proves no route.
        case 404:
            return failure.code.isEmpty || failure.code == "route_not_found" ? .unsupported : .refused
        case 400, 403, 409, 422: return .refused
        default: return .retry
        }
    }
}
