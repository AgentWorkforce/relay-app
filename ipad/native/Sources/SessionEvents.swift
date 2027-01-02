import Foundation

/// One stored event of an agent's session, as Cloud's
/// `GET /workspaces/:ws/reflex/sessions/:id/events` returns it. The kind and
/// role values are not published yet, so every field is optional on the wire
/// and an unknown kind reads as a plain activity row.
struct SessionEvent: Identifiable, Hashable, Codable, Sendable {
    /// What identifies one event across pages: the same event read twice
    /// (a poll overlapping the last page) merges into one row.
    struct Key: Hashable, Codable, Comparable, Sendable {
        var source: String
        var machineID: String
        var kind: String
        var eventID: String

        static func < (lhs: Key, rhs: Key) -> Bool {
            (lhs.source, lhs.machineID, lhs.kind, lhs.eventID) < (rhs.source, rhs.machineID, rhs.kind, rhs.eventID)
        }
    }

    enum Role: String, Codable, Sendable {
        /// A prompt the person (or a relayed sender) gave the agent.
        case person
        /// Text the agent wrote.
        case agent
        /// A tool call or its result.
        case tool
        /// Anything else: an unknown kind, a system note.
        case activity
    }

    /// The longest content kept in memory for one event. A tool result can be
    /// megabytes; the row shows its start and says it was cut.
    static let maximumStoredContent = 16_000

    fileprivate(set) var key: Key
    let ts: Date?
    let kind: String
    let type: String
    let actorRole: String
    let actorName: String
    let content: String
    /// The server or this app cut the content.
    let contentTruncated: Bool
    let toolName: String
    let toolStatus: String
    let filesTouched: [String]
    let subagentID: String

    var id: String { "\(key.source)|\(key.machineID)|\(key.kind)|\(key.eventID)" }

    init(key: Key, ts: Date?, kind: String = "", type: String = "", actorRole: String = "", actorName: String = "",
         content: String = "", contentTruncated: Bool = false, toolName: String = "", toolStatus: String = "",
         filesTouched: [String] = [], subagentID: String = "") {
        self.key = key
        self.ts = ts
        self.kind = kind
        self.type = type
        self.actorRole = actorRole
        self.actorName = actorName
        let cut = content.count > Self.maximumStoredContent
        self.content = cut ? String(content.prefix(Self.maximumStoredContent)) : content
        self.contentTruncated = contentTruncated || cut
        self.toolName = toolName
        self.toolStatus = toolStatus
        self.filesTouched = filesTouched
        self.subagentID = subagentID
    }

    /// How the chat draws the event, by `ChatEntryRules.role`: thinking
    /// is activity, a tool's call and its result are tool rows.
    var role: Role { entryRole.sessionRole }
}

/// Only the routing wrapper can establish Reader provenance. Unknown is History.
enum SessionEventsBackend: String, Codable, Sendable {
    case reader, history
    init(header: String?) { self = header == "reader" ? .reader : .history }
}

/// One page of a session's events.
struct SessionEventPage: Equatable, Sendable {
    let sessionID: String
    let events: [SessionEvent]
    /// The cursor for the next page in the requested order; nil on the last.
    let nextCursor: String?
    /// The body had no readable `nextCursor`, not even null: it does not say
    /// whether older events exist.
    var cursorMissing = false
    var backend: SessionEventsBackend = .history

    enum DecodeError: Error, Equatable {
        /// Cloud answered for another session.
        case wrongSession
        /// The body is not a page at all.
        case malformed
    }

    /// Reads a page leniently: an event with missing or mistyped fields keeps
    /// what it has, and only an event with nothing to key it by is dropped.
    /// A body for another session, or one that is not an object with an
    /// `events` array, throws.
    static func decode(_ data: Data, sessionID: String) throws -> SessionEventPage {
        guard let body = try? JSONDecoder().decode(Body.self, from: data) else { throw DecodeError.malformed }
        guard body.sessionId == sessionID else { throw DecodeError.wrongSession }
        return SessionEventPage(sessionID: sessionID, events: body.events.compactMap(\.event), nextCursor: body.nextCursor,
                                cursorMissing: body.cursorMissing)
    }

    private struct Body: Decodable {
        let sessionId: String
        let events: [LenientEvent]
        let nextCursor: String?
        let cursorMissing: Bool

        enum CodingKeys: String, CodingKey { case sessionId, events, nextCursor }
        init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            sessionId = try container.decode(String.self, forKey: .sessionId)
            events = try container.decode([LenientEvent].self, forKey: .events)
            let cursor = try? container.decodeIfPresent(String.self, forKey: .nextCursor)
            let next = (cursor ?? nil).flatMap { $0.isEmpty ? nil : $0 }
            let saysNull = (try? container.decodeNil(forKey: .nextCursor)) ?? false
            nextCursor = next
            cursorMissing = next == nil && !saysNull
        }
    }

    /// Never fails to decode, so one odd event cannot drop its page.
    struct LenientEvent: Decodable {
        let event: SessionEvent?

        private struct AnyKey: CodingKey {
            var stringValue: String
            var intValue: Int? { nil }
            init(_ string: String) { stringValue = string }
            init?(stringValue: String) { self.stringValue = stringValue }
            init?(intValue: Int) { nil }
        }

        init(from decoder: Decoder) throws {
            guard let container = try? decoder.container(keyedBy: AnyKey.self) else {
                event = nil
                return
            }
            func text(_ name: String) -> String {
                let key = AnyKey(name)
                if let value = try? container.decode(String.self, forKey: key) { return value }
                if let value = try? container.decode(Int64.self, forKey: key) { return String(value) }
                return ""
            }
            let ts: Date? = {
                let key = AnyKey("ts")
                if let value = try? container.decode(String.self, forKey: key) { return SessionEventPage.date(value) }
                if let millis = try? container.decode(Double.self, forKey: key) { return Date(timeIntervalSince1970: millis / 1000) }
                return nil
            }()
            let kind = text("kind"), content = text("content")
            var eventID = text("eventId")
            if eventID.isEmpty {
                // No id: key it by what it says, so the same event read on
                // two pages still merges. Without a time there is nothing.
                guard let ts else {
                    event = nil
                    return
                }
                // A time outside Int64 milliseconds (a bad `ts` such as
                // 1e19) cannot key the event: it is dropped, never a trap.
                guard let millis = Int64(exactly: (ts.timeIntervalSince1970 * 1000).rounded(.towardZero)) else {
                    event = nil
                    return
                }
                eventID = "ts:\(millis):\(SessionEventPage.fingerprint(kind + "\u{1F}" + content))"
            }
            let files = ((try? container.decode([LenientString].self, forKey: AnyKey("filesTouched"))) ?? [])
                .compactMap(\.value).filter { !$0.isEmpty }
            event = SessionEvent(
                key: .init(source: text("source"), machineID: text("machineId"), kind: kind, eventID: eventID),
                ts: ts, kind: kind, type: text("type"), actorRole: text("actorRole"), actorName: text("actorName"),
                content: content, contentTruncated: (try? container.decode(Bool.self, forKey: AnyKey("contentTruncated"))) ?? false,
                toolName: text("toolName"), toolStatus: text("toolStatus"), filesTouched: files,
                subagentID: text("subagentId"))
        }
    }

    private struct LenientString: Decodable {
        let value: String?
        init(from decoder: Decoder) throws { value = try? decoder.singleValueContainer().decode(String.self) }
    }

    static func date(_ value: String) -> Date? {
        (try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(value))
            ?? (try? Date.ISO8601FormatStyle().parse(value))
    }

    /// A stable FNV-1a hash; Swift's `Hasher` changes every launch.
    static func fingerprint(_ text: String) -> String {
        var hash: UInt64 = 0xcbf2_9ce4_8422_2325
        for byte in text.utf8 {
            hash ^= UInt64(byte)
            hash = hash &* 0x0000_0100_0000_01b3
        }
        return String(hash, radix: 16)
    }
}

/// The events request. The route has no tail and no `since`: the app reads
/// the newest page (`order=desc`) and follows its cursor to older pages.
enum SessionEventsRequest {
    enum Order: String, Sendable { case asc, desc }

    static let pageLimit = 100
    static let maximumLimit = 1000

    struct Spec: Equatable, Sendable {
        let order: Order
        let limit: Int
        let cursor: String?
    }

    static let newest = Spec(order: .desc, limit: pageLimit, cursor: nil)

    /// `/workspaces/<ws>/reflex/sessions/<id>/events?…`, or nil when the
    /// workspace is not a Cloud workspace id or the session id is unusable.
    static func path(workspaceID: String, sessionID: String, spec: Spec) -> String? {
        guard UUID(uuidString: workspaceID) != nil, !sessionID.isEmpty, sessionID.count <= 512,
              // A dot segment would change the path the request is authorized for.
              sessionID != ".", sessionID != ".." else { return nil }
        let segment = CharacterSet.urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))
        let query = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        guard let session = sessionID.addingPercentEncoding(withAllowedCharacters: segment) else { return nil }
        var items = ["limit=\(min(max(spec.limit, 1), maximumLimit))", "order=\(spec.order.rawValue)"]
        if let cursor = spec.cursor, !cursor.isEmpty {
            guard let encoded = cursor.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
            items.append("cursor=\(encoded)")
        }
        return "/workspaces/\(workspaceID.lowercased())/reflex/sessions/\(session)/events?" + items.joined(separator: "&")
    }

    /// The server no longer has the session: its cached copy is deleted;
    /// what is on screen stays until the chat closes.
    static func sessionGone(status: Int?) -> Bool { status == 404 }

    /// This account may no longer read the session (403, or a 401 that
    /// outlived the credential refresh): its events leave the screen and disk.
    static func accessRevoked(status: Int?) -> Bool { status == 401 || status == 403 }

    /// The server dropped the cursor (409 `cursor_backend_transition`, 410
    /// `cursor_expired`, a lost-cursor 501): paging restarts from the newest
    /// page.
    static func cursorLost(status: Int?, code: String, reason: String = "") -> Bool {
        status == 410 || status == 409 || code == "cursor_expired" || code == "cursor_backend_transition"
            || (status == 501 && notImplemented(code: code, reason: reason) == .cursorLost)
    }

    /// The server will not serve this session's events: a final 501. The
    /// store reads the session no more until it is dropped. (Three unknown
    /// 501s in a row make the store final too; see `SessionEventStore`.)
    static func unavailable(status: Int?, code: String, reason: String = "") -> Bool {
        status == 501 && notImplemented(code: code, reason: reason) == .permanent
    }

    /// What a session events 501 means.
    enum NotImplemented: Equatable, Sendable {
        /// The cursor does not fit the session: paging restarts.
        case cursorLost
        /// Not served yet (a session still being written): retried like a 500.
        case transient
        /// Never served for this session: the store is final at once.
        case permanent
        /// An identifier the app does not know, or none (a route in front may
        /// drop the body): retried slowly, final after a few in a row.
        case unknown
    }

    /// Unknown 501s in a row that make the store final.
    static let unknownNotImplementedLimit = 3

    /// What identifies a 501: the reason when there is one, else the code
    /// unless it is empty or the shared `unsupported_by_backend`; nil when
    /// neither says anything.
    static func notImplementedIdentifier(code: String, reason: String) -> String? {
        if !reason.isEmpty { return reason }
        if !code.isEmpty, code != "unsupported_by_backend" { return code }
        return nil
    }

    /// Classifies a 501 from its `error.code` and `error.reason`.
    static func notImplemented(code: String, reason: String) -> NotImplemented {
        guard let identifier = notImplementedIdentifier(code: code, reason: reason) else { return .unknown }
        switch identifier {
        case "canonical_cursor_scope", "foreign_cursor": return .cursorLost
        case "session_partial", "history_floor_unknown_session": return .transient
        case "history_floor": return .permanent
        default: return identifier.hasPrefix("events_canonical_") ? .permanent : .unknown
        }
    }
}

/// Persisted protection for an actual edit or deletion; loaded edits reuse the row payload.
struct SessionEventMutation: Codable, Equatable, Sendable {
    static let maximumCount = 5_000
    static let maximumBytes = 1024 * 1024

    var key: SessionEvent.Key
    /// Only pending edits below the loaded range carry a payload. A loaded
    /// edited row is already in `events`; its mutation is a compact marker.
    var event: SessionEvent?
    var ts: Date?
    var removed = false
    /// False for a row first seen live, awaiting a matching Reader page.
    var isEdit = true
}

/// The transcript and mutation metadata kept together on disk.
struct SessionEventSnapshot: Codable, Equatable, Sendable {
    var sessionID: String
    var events: [SessionEvent]
    var olderCursor: String?
    var reachedStart: Bool
    var backend: SessionEventsBackend? = nil
    var mutations: [SessionEventMutation]? = nil
    /// Protection overflow requires a new base. Such a snapshot cannot be cached.
    var requiresResync: Bool? = nil

    var mutationBudgetValid: Bool {
        guard let mutations else { return true }
        guard mutations.count <= SessionEventMutation.maximumCount,
              let data = try? JSONEncoder().encode(mutations) else { return false }
        return data.count <= SessionEventMutation.maximumBytes
    }

    /// Preserve the bounded protection of a trimmed edited row as a pending
    /// payload. If it cannot fit, invalidate the cache rather than lose edits.
    func keepingNewest(_ count: Int) -> SessionEventSnapshot {
        guard events.count > count else { return self }
        var kept = self
        kept.events = Array(events.suffix(max(count, 0)))
        kept.olderCursor = nil
        kept.reachedStart = false
        guard mutationBudgetValid else {
            kept.mutations = nil
            kept.requiresResync = true
            return kept
        }
        let dropped = Dictionary(events.prefix(events.count - kept.events.count).map { ($0.key, $0) }, uniquingKeysWith: { _, last in last })
        // A bounded cache may forget new rows outside its retained window.
        // Actual edits/deletions still retain protection when rows are trimmed.
        kept.mutations = kept.mutations?.filter { $0.isEdit || $0.removed || dropped[$0.key] == nil }
        if kept.mutations?.isEmpty == true { kept.mutations = nil }
        var bytes = (try? JSONEncoder().encode(kept.mutations ?? []))?.count ?? 0
        for index in kept.mutations?.indices ?? 0..<0 {
            guard var mutation = kept.mutations?[index], !mutation.removed, mutation.event == nil,
                  let event = dropped[mutation.key] else { continue }
            let oldBytes = (try? JSONEncoder().encode(mutation))?.count ?? 0
            mutation.event = event
            let newBytes = (try? JSONEncoder().encode(mutation))?.count ?? Int.max
            guard newBytes <= SessionEventMutation.maximumBytes,
                  bytes - oldBytes <= SessionEventMutation.maximumBytes - newBytes else {
                kept.mutations = nil
                kept.requiresResync = true
                break
            }
            bytes += newBytes - oldBytes
            kept.mutations?[index] = mutation
        }
        return kept
    }
}

/// Where snapshots persist between launches: the one persistence seam.
/// `save`, `remove` and `removeAll` keep their order; `save` returns at once.
protocol SessionEventSnapshotStore: AnyObject, Sendable {
    func load(workspaceID: String, sessionID: String) async -> SessionEventSnapshot?
    func save(_ snapshot: SessionEventSnapshot, workspaceID: String)
    func remove(workspaceID: String, sessionID: String)
    func removeAll()
}

/// Keeps nothing: UI tests use it so every launch starts from the fixture.
final class MemoryOnlySessionEventSnapshots: SessionEventSnapshotStore, @unchecked Sendable {
    func load(workspaceID: String, sessionID: String) async -> SessionEventSnapshot? { nil }
    func save(_ snapshot: SessionEventSnapshot, workspaceID: String) {}
    func remove(workspaceID: String, sessionID: String) {}
    func removeAll() {}
}

/// One session's events in time order, merged from pages by key.
///
/// The live store is capped like the disk copy. Only a newest-page merge
/// trims, and only the oldest events: to the newest `liveLimit` until the
/// person reads older history, and from their first older read on, to
/// `pagedBackLimit` or to what was held after the last older page,
/// whichever is more. So a poll never trims rows a person scrolled back to
/// load; only events that arrive after more than that many are held push
/// the oldest out.
///
/// A trim keeps older paging going below what is held: the store remembers
/// each page's next cursor with the page's oldest event, and after a trim
/// the older cursor becomes the one whose page starts nearest above the new
/// oldest event. Pages that bring back only held events on the way down do
/// not stop automatic older loading. With no such cursor (a restored
/// snapshot), paging restarts from the newest page, in the same way.
struct SessionEventStore: Equatable, Sendable {
    /// The most events a store keeps before any older page was read.
    static let liveLimit = 1_000
    /// The floor of the cap once an older page has added events.
    static let pagedBackLimit = 5_000

    let sessionID: String
    /// Oldest first, by time and then key.
    private(set) var events: [SessionEvent] = []
    private(set) var backend: SessionEventsBackend?
    var acceptsLive: Bool { loaded && backend == .reader && !needsResync }
    /// The cursor for the next older page; nil before the first page and
    /// after a lost cursor.
    private(set) var olderCursor: String?
    /// The server confirmed that nothing is older than what is held: a page
    /// with events, or an older page, whose `nextCursor` is null. An empty
    /// newest page (a new session, or one not indexed yet) confirms nothing.
    private(set) var reachedStart = false
    /// A newest page confirmed the start (or a snapshot restored it), so a
    /// later one that starts at the same event but has a cursor shows that
    /// older history arrived since.
    private var startSaidByNewestPage = false
    /// A newest page has been read (or restored from a snapshot).
    private(set) var loaded = false
    /// Failed reads in a row; a success resets it.
    private(set) var failures = 0
    /// Unknown 501s in a row (`SessionEventsRequest.NotImplemented.unknown`);
    /// a success or any other failure resets it. At the limit the store is
    /// final.
    private(set) var unknownNotImplemented = 0
    /// The last read failed and the store's paging has to restart.
    private var restarting = false
    /// Restarts after a lost cursor since older paging last added events.
    private var restarts = 0
    /// Older pages stop loading on their own (a tap still loads one) after
    /// an older page added nothing, an older read failed, or the cursor was
    /// lost twice in a row. An older page that adds events resumes them.
    private(set) var olderAutoLoadStopped = false
    /// The server answered that it will not serve this session (a 501):
    /// no further read, newest or older, and no timer. In memory only; it
    /// ends when the store is dropped and is not part of the snapshot.
    private(set) var unavailable = false
    private var keys: Set<SessionEvent.Key> = []
    /// The server's `Retry-After` on the last failed read (429 or 503): no
    /// read of this session before then. A success clears it.
    private(set) var retryAt: Date?
    /// Counts the live stream's changes, so a page asked for before a change
    /// does not undo it.
    private(set) var liveSequence = 0
    private struct LiveChange: Equatable, Sendable {
        var sequence: Int
        var event: SessionEvent?
        var ts: Date?
        var isEdit = true
        var removed = false
        var byteSize = 0
    }
    private(set) var needsResync = false
    private var unsafeAfterSequence = 0
    private(set) var retainedMutationBytes = 0
    var retainedMutationCount: Int { liveChanges.count }
    /// Actual edits and tombstones protect lagging reads. First-seen live rows
    /// have compact markers until Reader confirms their payload.
    private var liveChanges: [SessionEvent.Key: LiveChange] = [:]
    /// What a newest-page merge trims to; nil until an older page is read
    /// (then `liveLimit` no longer applies).
    private var pagedBackCap: Int?
    /// A page's next cursor and the page's oldest event: reading it returns
    /// what is older than that event.
    private struct PageCursor: Equatable, Sendable {
        let cursor: String
        let oldest: SessionEvent
    }
    /// The cursors of pages whose oldest event is still held, by that event.
    private var pageCursors: [SessionEvent.Key: PageCursor] = [:]
    /// Older paging is walking down through events already held, after a
    /// trim or from a trimmed snapshot: a page that adds nothing does not
    /// stop automatic loading until one adds events or the start is reached.
    private(set) var rewalking = false

    /// The most events a newest-page merge keeps now.
    var cap: Int { pagedBackCap ?? Self.liveLimit }

    init(sessionID: String) { self.sessionID = sessionID }

    init(snapshot: SessionEventSnapshot) {
        sessionID = snapshot.sessionID
        backend = snapshot.backend ?? .history
        olderCursor = snapshot.olderCursor
        reachedStart = snapshot.reachedStart && !snapshot.events.isEmpty
        startSaidByNewestPage = reachedStart
        loaded = true
        // A trimmed snapshot has no cursor: older paging restarts from the newest page.
        restarting = snapshot.olderCursor == nil && !reachedStart
        rewalking = restarting
        merge(snapshot.events)
        if snapshot.requiresResync == true {
            invalidateProtection()
        } else if let mutations = snapshot.mutations, !mutations.isEmpty {
            liveSequence = 1
            for mutation in mutations {
                if !mutation.removed, mutation.event == nil, !keys.contains(mutation.key) {
                    invalidateProtection()
                    break
                }
                setChange(mutation.key, LiveChange(sequence: 1,
                    event: keys.contains(mutation.key) ? nil : mutation.event,
                    ts: mutation.ts, isEdit: mutation.isEdit, removed: mutation.removed))
            }
        }
    }

    var snapshot: SessionEventSnapshot {
        let mutations = liveChanges.keys.sorted().compactMap { key -> SessionEventMutation? in
            guard let change = liveChanges[key] else { return nil }
            return mutation(key, change)
        }
        return SessionEventSnapshot(sessionID: sessionID, events: events, olderCursor: olderCursor,
            reachedStart: reachedStart, backend: backend, mutations: mutations.isEmpty ? nil : mutations,
            requiresResync: needsResync ? true : nil)
    }

    var newest: SessionEvent? { events.last }
    /// Older history may exist. With nothing held and no cursor there is
    /// nothing to be older than; the next newest page says.
    var hasOlder: Bool { loaded && !reachedStart && !unavailable && (olderCursor != nil || !events.isEmpty) }

    /// The request that reads the next older page: the newest page again
    /// when the cursor was lost, nil when the start was reached or the
    /// session is unavailable.
    var olderRequest: SessionEventsRequest.Spec? {
        if needsResync, !unavailable { return SessionEventsRequest.newest }
        guard hasOlder else { return nil }
        guard let olderCursor, !restarting else { return SessionEventsRequest.newest }
        return .init(order: .desc, limit: SessionEventsRequest.pageLimit, cursor: olderCursor)
    }

    /// Merges a page read with `spec`. A newest page sets the older cursor
    /// the first time, after a restart, and when it shares no event with
    /// what is held (a gap: older pages are read again and merge in), while
    /// the start is not known, and when it shows that older history arrived.
    /// Ordinary pages preserve live mutations. An explicit resync reconciles
    /// mutations made before its request within the covered range; live changes
    /// arriving after that request remain authoritative.
    /// Returns whether anything a snapshot holds changed.
    @discardableResult
    mutating func apply(_ page: SessionEventPage, for spec: SessionEventsRequest.Spec,
                        liveSequence askedAt: Int? = nil, resync: Bool = false) -> Bool {
        guard page.sessionID == sessionID else { return false }
        // IDs and cursors are meaningful only within the backend that issued them.
        let switched = backend != nil && backend != page.backend
        let restartingProtection = needsResync && resync && spec.cursor == nil
            && (askedAt ?? liveSequence) >= unsafeAfterSequence
        guard !needsResync || switched || restartingProtection else { return false }
        if switched || restartingProtection { forgetEvents() }
        backend = page.backend
        let asked = switched || restartingProtection ? liveSequence : (askedAt ?? liveSequence)
        let snapshotBefore = snapshot
        failures = 0
        retryAt = nil
        unknownNotImplemented = 0
        let before = (olderCursor, reachedStart)
        let pageOldest = page.events.min(by: Self.ordered)
        let saysStart = page.nextCursor == nil && !page.cursorMissing && (spec.cursor != nil || !page.events.isEmpty)
        if spec.cursor == nil {
            let overlaps = page.events.contains { heldKey(for: $0.key) != nil }
            let startUnknown = olderCursor == nil && !reachedStart
            var olderArrived = false
            if reachedStart, startSaidByNewestPage, page.nextCursor != nil, let pageOldest, let oldest = events.first {
                olderArrived = !Self.ordered(oldest, pageOldest)
            }
            let gap = !overlaps && !events.isEmpty && !page.events.isEmpty
            if !loaded || restarting || startUnknown || olderArrived || gap {
                olderCursor = page.nextCursor
                reachedStart = saysStart
                startSaidByNewestPage = saysStart
                // More history than was thought: the chat loads it.
                if olderArrived { olderAutoLoadStopped = false }
            }
            loaded = true
            restarting = false
        }
        let authoritative = resync && spec.cursor == nil
        if authoritative {
            reconcile(page, oldest: pageOldest, asked: asked)
            if needsResync { return true }
        }
        let countBefore = events.count
        let held = Dictionary(events.map { ($0.key, $0) }, uniquingKeysWith: { _, last in last })
        let current = page.events.compactMap { event -> SessionEvent? in
            guard let change = liveChanges[event.key] else { return event }
            let live = change.event ?? held[event.key]
            // First-seen live rows remain unconfirmed until Reader returns the
            // same payload. A differing first poll can be a lagging revision.
            guard change.isEdit || change.sequence > asked || live != event else { return event }
            return change.removed ? nil : live
        }
        var merged = merge(current)
        for event in page.events {
            if let change = liveChanges[event.key], !change.isEdit, change.sequence <= asked,
               event == (change.event ?? held[event.key]) {
                removeChange(event.key)
            }
        }
        if let next = page.nextCursor, let oldest = pageOldest, keys.contains(oldest.key) {
            pageCursors[oldest.key] = PageCursor(cursor: next, oldest: oldest)
        }
        if spec.cursor != nil {
            olderCursor = page.nextCursor
            reachedStart = saysStart
            startSaidByNewestPage = false
            // From the first older read on, a poll trims nothing they load.
            pagedBackCap = max(Self.pagedBackLimit, events.count, pagedBackCap ?? 0)
            if events.count > countBefore {
                olderAutoLoadStopped = false
                restarts = 0
                rewalking = false
            } else if !rewalking {
                olderAutoLoadStopped = true
            }
            if reachedStart { rewalking = false }
        } else if trimToCap() {
            merged = true
        }
        compactChanges()
        if events.isEmpty {
            reachedStart = false
            startSaidByNewestPage = false
        }
        if switched, spec.cursor != nil {
            // A later page cannot establish the newest end of a new transcript.
            olderCursor = nil
            reachedStart = false
            restarting = true
            rewalking = true
            loaded = false
        }
        return switched || merged || before.0 != olderCursor || before.1 != reachedStart || snapshotBefore != snapshot
    }

    /// Unchanged held replay rows are observations, not edits. First-seen live
    /// rows require Reader confirmation; actual edits/deletions stay protected.
    @discardableResult
    mutating func applyLive(_ delta: SessionLiveDelta) -> Bool {
        guard acceptsLive else { return false }
        let before = snapshot
        let floor = reachedStart ? nil : events.lazy.compactMap(\.ts).first
        let held = Dictionary(events.map { ($0.key, $0) }, uniquingKeysWith: { _, last in last })
        let revisions = Dictionary(delta.events.map { ($0.key, $0) }, uniquingKeysWith: { _, last in last }).values
        var incoming: [SessionEvent] = []
        if !delta.isEmpty { liveSequence += 1 }
        for event in revisions {
            let prior = liveChanges[event.key]
            let below = floor.map { floor in event.ts.map { $0 < floor } ?? false } ?? false
            let display = !below || held[event.key] != nil || prior?.removed == true
            if display { incoming.append(event) }
            if let previous = held[event.key] {
                if previous != event {
                    setChange(event.key, LiveChange(sequence: liveSequence, event: nil, ts: event.ts))
                }
            } else if prior?.removed == true || !display || prior?.isEdit == true {
                if prior?.event != event || prior?.removed == true {
                    setChange(event.key, LiveChange(sequence: liveSequence,
                        event: display ? nil : event, ts: event.ts))
                }
            } else {
                setChange(event.key, LiveChange(sequence: liveSequence, event: nil, ts: event.ts, isEdit: false))
            }
        }
        merge(incoming)
        for key in delta.removed {
            if liveChanges[key]?.removed != true {
                let ts = liveChanges[key]?.ts ?? held[key]?.ts
                setChange(key, LiveChange(sequence: liveSequence, event: nil, ts: ts, removed: true))
            }
            drop([key])
        }
        _ = trimToCap()
        compactChanges()
        return before != snapshot
    }

    /// Resync acknowledges earlier edits only in the covered range. Rows
    /// changed after the request remain protected by their sequence.
    private mutating func reconcile(_ page: SessionEventPage, oldest: SessionEvent?, asked: Int) {
        let whole = page.nextCursor == nil && !page.cursorMissing
        let returned = Dictionary(page.events.map { ($0.key, $0) }, uniquingKeysWith: { _, last in last })
        let present = Set(returned.keys)
        func covered(_ key: SessionEvent.Key, _ ts: Date?) -> Bool {
            if whole || present.contains(key) { return true }
            guard let start = oldest?.ts, let ts else { return false }
            return ts > start
        }
        var acknowledged: [SessionEvent] = []
        for (key, change) in liveChanges where change.sequence <= asked && covered(key, change.ts) {
            if let event = returned[key] {
                if change.isEdit {
                    acknowledged.append(event)
                    setChange(key, LiveChange(sequence: asked, event: nil, ts: event.ts))
                } else {
                    removeChange(key)
                }
            } else {
                setChange(key, LiveChange(sequence: asked, event: nil, ts: change.ts, removed: true))
            }
        }
        guard !needsResync else { return }
        merge(acknowledged)
        let gone = events.filter { event in
            covered(event.key, event.ts) && !present.contains(event.key)
                && (liveChanges[event.key]?.sequence ?? 0) <= asked
        }
        for event in gone {
            setChange(event.key, LiveChange(sequence: asked, event: nil, ts: event.ts, removed: true))
        }
        guard !needsResync else { return }
        drop(Set(gone.map(\.key)))
        if backend != .reader {
            liveChanges = [:]
            retainedMutationBytes = 0
        }
    }

    private func mutation(_ key: SessionEvent.Key, _ change: LiveChange) -> SessionEventMutation {
        SessionEventMutation(key: key, event: change.event, ts: change.ts, removed: change.removed, isEdit: change.isEdit)
    }

    /// Bound both metadata and pending payloads. Overflow stops live merging
    /// and invalidates the cache until a newly requested base replaces it.
    private mutating func setChange(_ key: SessionEvent.Key, _ value: LiveChange) {
        guard !needsResync else { return }
        var change = value
        guard let encoded = try? JSONEncoder().encode(mutation(key, change)) else {
            invalidateProtection()
            return
        }
        // Include an array separator per entry and reserve its enclosing brackets.
        let cost = encoded.count + 1
        let previous = liveChanges[key]?.byteSize ?? 0
        guard liveChanges.count + (liveChanges[key] == nil ? 1 : 0) <= SessionEventMutation.maximumCount,
              cost <= SessionEventMutation.maximumBytes - 2,
              retainedMutationBytes - previous <= SessionEventMutation.maximumBytes - 2 - cost else {
            invalidateProtection()
            return
        }
        change.byteSize = cost
        retainedMutationBytes += cost - previous
        liveChanges[key] = change
    }

    private mutating func removeChange(_ key: SessionEvent.Key) {
        if let previous = liveChanges.removeValue(forKey: key) { retainedMutationBytes -= previous.byteSize }
    }

    private mutating func invalidateProtection() {
        needsResync = true
        unsafeAfterSequence = liveSequence
        liveChanges = [:]
        retainedMutationBytes = 0
    }

    private mutating func compactChanges() {
        for (key, change) in liveChanges where !change.removed {
            if keys.contains(key), change.event != nil {
                var compact = change
                compact.event = nil
                setChange(key, compact)
            } else if !keys.contains(key), !change.isEdit {
                removeChange(key)
            }
        }
    }

    private mutating func drop(_ gone: Set<SessionEvent.Key>) {
        keys.subtract(gone)
        events.removeAll { gone.contains($0.key) }
        for key in gone {
            pageCursors[key] = nil
        }
    }

    /// Only the complete backend-local key identifies a row. Missing machine
    /// information cannot establish that it is the same event on another host.
    private func heldKey(for key: SessionEvent.Key) -> SessionEvent.Key? {
        keys.contains(key) ? key : nil
    }

    /// Records a failed read. A lost cursor restarts paging from the newest
    /// page; a final 501, or the third unknown 501 in a row, makes the store
    /// final; a transient 501 is retried like a 500. What is held stays.
    /// `older`: the read was for older history. `retryAfter`: the server's
    /// `Retry-After` in seconds, kept for a 429 or 503.
    mutating func failed(status: Int?, code: String, reason: String = "", older: Bool = false,
                         retryAfter: Int? = nil, now: Date = Date()) {
        failures += 1
        retryAt = RetryAfter.wait(status: status, seconds: retryAfter).map { now.addingTimeInterval($0) }
        if older { olderAutoLoadStopped = true }
        if status == 501, SessionEventsRequest.notImplemented(code: code, reason: reason) == .unknown {
            unknownNotImplemented += 1
            if unknownNotImplemented >= SessionEventsRequest.unknownNotImplementedLimit { unavailable = true }
            return
        }
        unknownNotImplemented = 0
        if SessionEventsRequest.unavailable(status: status, code: code, reason: reason) {
            unavailable = true
            return
        }
        if SessionEventsRequest.cursorLost(status: status, code: code, reason: reason) {
            restarting = true
            olderCursor = nil
            restarts += 1
            if restarts >= 2 { olderAutoLoadStopped = true }
        }
    }

    /// Drops every event and cursor, keeping the failure count, so the chat
    /// shows nothing from a session this account may no longer read.
    mutating func forgetEvents() {
        events = []
        backend = nil
        keys = []
        olderCursor = nil
        reachedStart = false
        startSaidByNewestPage = false
        liveChanges = [:]
        retainedMutationBytes = 0
        needsResync = false
        unsafeAfterSequence = 0
        liveSequence = 0
        loaded = false
        restarting = false
        restarts = 0
        olderAutoLoadStopped = false
        pagedBackCap = nil
        pageCursors = [:]
        rewalking = false
    }

    /// Drops the oldest events beyond `cap`. The older cursor pointed below
    /// the dropped events, so it becomes the cursor of the page that starts
    /// nearest above the new oldest event (reading it brings back a few held
    /// events, then what is below); without one, paging restarts from the
    /// newest page. Returns whether any went.
    private mutating func trimToCap() -> Bool {
        guard events.count > cap else { return false }
        let dropped = events.prefix(events.count - cap)
        for event in dropped {
            if var change = liveChanges[event.key], !change.removed {
                if change.isEdit {
                    change.event = event
                    setChange(event.key, change)
                } else {
                    removeChange(event.key)
                }
            }
            keys.remove(event.key)
        }
        events.removeFirst(dropped.count)
        pageCursors = pageCursors.filter { keys.contains($0.key) }
        let resume = pageCursors.values.min { Self.ordered($0.oldest, $1.oldest) }
        olderCursor = resume?.cursor
        restarting = resume == nil
        reachedStart = false
        rewalking = true
        return true
    }

    @discardableResult
    private mutating func merge(_ incoming: [SessionEvent]) -> Bool {
        guard !incoming.isEmpty else { return false }
        var changed = false
        var positions = Dictionary(uniqueKeysWithValues: events.indices.map { (events[$0].key, $0) })
        for var event in incoming {
            // The held row keeps its key, so it stays the same row on screen.
            if let held = heldKey(for: event.key) { event.key = held }
            if let index = positions[event.key] {
                guard events[index] != event else { continue }
                events[index] = event
            } else {
                keys.insert(event.key)
                positions[event.key] = events.count
                events.append(event)
            }
            changed = true
        }
        if changed { events.sort(by: Self.ordered) }
        return changed
    }

    static func ordered(_ lhs: SessionEvent, _ rhs: SessionEvent) -> Bool {
        let left = lhs.ts ?? .distantPast, right = rhs.ts ?? .distantPast
        return left != right ? left < right : lhs.key < rhs.key
    }
}

/// How often the open chat re-reads its session's newest page, by how old
/// the session's activity is.
enum SessionEventPolling {
    static let activeInterval: TimeInterval = 5
    static let idleInterval: TimeInterval = 15
    static let quietInterval: TimeInterval = 60
    static let dormantInterval: TimeInterval = 5 * 60
    static let activeWindow: TimeInterval = 2 * 60
    static let idleWindow: TimeInterval = 60 * 60
    static let quietWindow: TimeInterval = 24 * 60 * 60
    /// At this age or older there is no timer.
    static let dormantWindow: TimeInterval = 7 * 24 * 60 * 60
    /// With nothing loaded and no chat messages.
    static let unknownInterval: TimeInterval = idleInterval
    static let maximumBackoff: TimeInterval = 2 * 60
    /// The shortest gap between two newest-page reads of one session, so a
    /// burst of chat messages reads at most once per interval.
    static let minimumSpacing: TimeInterval = activeInterval

    /// Age under the window → interval, youngest first.
    static let tiers: [(window: TimeInterval, interval: TimeInterval)] = [
        (activeWindow, activeInterval), (idleWindow, idleInterval),
        (quietWindow, quietInterval), (dormantWindow, dormantInterval),
    ]

    /// The wait before the next read, or nil for no timer. The reference is
    /// the later of the newest event and the chat's newest message: 5 s
    /// under 2 minutes old, 15 s under an hour, 60 s under a day, 5 minutes
    /// under a week, no timer after; 15 s with no reference. Failures in a
    /// row double it, up to 2 minutes, never below the base. A failed read
    /// in the no-timer tier is retried every 5 minutes until one succeeds.
    /// After an unknown 501 (`unknownNotImplemented` > 0) the wait is at
    /// least 2 minutes. An unavailable session has no timer. `retryAt`, from
    /// the server's `Retry-After`, is the earliest next read in any tier.
    static func interval(newestEventAt newest: Date?, chatActivityAt chat: Date? = nil, now: Date, failures: Int,
                         unavailable: Bool = false, unknownNotImplemented: Int = 0, retryAt: Date? = nil) -> TimeInterval? {
        guard !unavailable else { return nil }
        if let asked = retryAt?.timeIntervalSince(now), asked > 0 {
            let usual = interval(newestEventAt: newest, chatActivityAt: chat, now: now, failures: failures,
                                 unknownNotImplemented: unknownNotImplemented)
            return max(asked, usual ?? 0)
        }
        let tier = baseInterval(reference: [newest, chat].compactMap { $0 }.max(), now: now)
        let retry: TimeInterval? = failures > 0 || unknownNotImplemented > 0 ? dormantInterval : nil
        guard let base = tier ?? retry else { return nil }
        if unknownNotImplemented > 0 { return max(base, maximumBackoff) }
        guard failures > 0 else { return base }
        return max(base, min(base * pow(2, Double(min(failures, 10))), maximumBackoff))
    }

    static func baseInterval(reference: Date?, now: Date) -> TimeInterval? {
        guard let reference else { return unknownInterval }
        let age = now.timeIntervalSince(reference)
        return tiers.first { age < $0.window }?.interval
    }
}
