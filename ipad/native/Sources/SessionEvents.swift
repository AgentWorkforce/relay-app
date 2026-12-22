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

    let key: Key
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

/// One page of a session's events.
struct SessionEventPage: Equatable, Sendable {
    let sessionID: String
    let events: [SessionEvent]
    /// The cursor for the next page in the requested order; nil on the last.
    let nextCursor: String?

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
        return SessionEventPage(sessionID: sessionID, events: body.events.compactMap(\.event), nextCursor: body.nextCursor)
    }

    private struct Body: Decodable {
        let sessionId: String
        let events: [LenientEvent]
        let nextCursor: String?

        enum CodingKeys: String, CodingKey { case sessionId, events, nextCursor }
        init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            sessionId = try container.decode(String.self, forKey: .sessionId)
            events = try container.decode([LenientEvent].self, forKey: .events)
            let cursor = try? container.decodeIfPresent(String.self, forKey: .nextCursor)
            nextCursor = (cursor ?? nil).flatMap { $0.isEmpty ? nil : $0 }
        }
    }

    /// Never fails to decode, so one odd event cannot drop its page or live frame.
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
/// A read names the session's stored `source` only when the server reported
/// it (the summary list, or events it returned); otherwise it is left out and
/// the server resolves it, opening the session from its stored transcript
/// without waiting for the search index. Cursors are opaque and
/// sent back exactly as the server gave them.
enum SessionEventsRequest {
    enum Order: String, Sendable { case asc, desc }

    static let pageLimit = 100
    static let maximumLimit = 1000

    struct Spec: Equatable, Sendable {
        let order: Order
        let limit: Int
        let cursor: String?
        /// The session's stored source; the client fills it in for each read.
        var source: String? = nil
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
        if let source = spec.source?.trimmingCharacters(in: .whitespacesAndNewlines), !source.isEmpty {
            guard source.count <= 512, let encoded = source.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
            items.append("source=\(encoded)")
        }
        if let cursor = spec.cursor, !cursor.isEmpty {
            guard let encoded = cursor.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
            items.append("cursor=\(encoded)")
        }
        return "/workspaces/\(workspaceID.lowercased())/reflex/sessions/\(session)/events?" + items.joined(separator: "&")
    }

    /// `/workspaces/<ws>/reflex/sessions/<id>/live?source=…`: the session's
    /// new events as they are stored, or nil as for `path`.
    static func livePath(workspaceID: String, sessionID: String, source: String, cursor: String?) -> String? {
        let query = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        guard !source.isEmpty, let events = path(workspaceID: workspaceID, sessionID: sessionID, spec: newest),
              let end = events.range(of: "/events?", options: .backwards),
              let source = source.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
        var live = events[..<end.lowerBound] + "/live?source=\(source)"
        if let cursor, !cursor.isEmpty {
            guard let encoded = cursor.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
            live += "&cursor=\(encoded)"
        }
        return String(live)
    }

    /// The server has the session but has not finished indexing it: a 503 or
    /// 501 whose reason is `session_partial`. It is read again after the
    /// server's `Retry-After` (else `indexingDelay`), at most
    /// `indexingRetryLimit` times in a row; opening the chat again tries once more.
    static func indexing(status: Int?, code: String, reason: String) -> Bool {
        (status == 503 || status == 501) && (reason == "session_partial" || code == "session_partial")
    }

    /// `session_partial` answers in a row after which the chat stops reading.
    static let indexingRetryLimit = 24
    /// The wait between reads while indexing, when the server names none.
    static let indexingDelay: TimeInterval = 5
    /// The longest wait between reads while indexing, whatever the server asks.
    static let indexingMaximumDelay: TimeInterval = 60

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

/// What a session's event store holds, as one Codable value: what the
/// on-disk cache reads and writes.
struct SessionEventSnapshot: Codable, Equatable, Sendable {
    var sessionID: String
    var events: [SessionEvent]
    var olderCursor: String?
    var reachedStart: Bool

    /// The newest `count` events. Dropping older ones loses the place the
    /// older cursor points after, so paging restarts from the newest page.
    func keepingNewest(_ count: Int) -> SessionEventSnapshot {
        guard events.count > count else { return self }
        return SessionEventSnapshot(sessionID: sessionID, events: Array(events.suffix(max(count, 0))),
                                    olderCursor: nil, reachedStart: false)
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
    /// The cursor for the next older page; nil before the first page and
    /// after a lost cursor.
    private(set) var olderCursor: String?
    /// The oldest page has been read.
    private(set) var reachedStart = false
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
    /// The last read was answered `session_partial`: the session is still
    /// being indexed. Cleared by the next read that succeeds or fails otherwise.
    private(set) var indexing = false
    /// `session_partial` answers in a row.
    private(set) var indexingRetries = 0
    /// The wait the last `session_partial` answer asked for, in seconds.
    private(set) var indexingRetryAfter: TimeInterval?
    /// Indexing answers reached `SessionEventsRequest.indexingRetryLimit`:
    /// no timer until the chat is opened again.
    var indexingGaveUp: Bool { indexing && indexingRetries >= SessionEventsRequest.indexingRetryLimit }
    private var keys: Set<SessionEvent.Key> = []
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
    /// Events the live stream delivered, and events it said are gone. A page
    /// can be a minute older than the stream, so it changes neither.
    private var liveKeys: Set<SessionEvent.Key> = []
    private var liveRemoved: Set<SessionEvent.Key> = []
    /// The live stream does not reach back to the pages read so far. Older
    /// paging restarts from the newest page until a page meets the stream.
    private(set) var liveGap = false
    /// The stream had to start over: the next newest page replaces what is
    /// held, because stored events changed under it.
    private var replacing = false

    /// The most events a newest-page merge keeps now.
    var cap: Int { pagedBackCap ?? Self.liveLimit }

    init(sessionID: String) { self.sessionID = sessionID }

    init(snapshot: SessionEventSnapshot) {
        sessionID = snapshot.sessionID
        olderCursor = snapshot.olderCursor
        reachedStart = snapshot.reachedStart
        loaded = true
        // A trimmed snapshot has no cursor: older paging restarts from the newest page.
        restarting = snapshot.olderCursor == nil && !snapshot.reachedStart
        rewalking = restarting
        merge(snapshot.events)
    }

    var snapshot: SessionEventSnapshot {
        // Across a live gap the cursor points below what is missing, so a copy
        // restored from here pages down from the newest page instead.
        SessionEventSnapshot(sessionID: sessionID, events: events, olderCursor: liveGap ? nil : olderCursor,
                             reachedStart: !liveGap && reachedStart)
    }

    var newest: SessionEvent? { events.last }
    var hasOlder: Bool { loaded && !reachedStart && !unavailable }

    /// The request that reads the next older page: the newest page again
    /// when the cursor was lost, nil when the start was reached or the
    /// session is unavailable.
    var olderRequest: SessionEventsRequest.Spec? {
        guard loaded, !reachedStart, !unavailable else { return nil }
        guard let olderCursor, !restarting else { return SessionEventsRequest.newest }
        return .init(order: .desc, limit: SessionEventsRequest.pageLimit, cursor: olderCursor)
    }

    /// Merges a page read with `spec`. A newest page sets the older cursor
    /// the first time, after a restart, and when it shares no event with
    /// what is held (a gap: older pages are read again and merge in).
    /// Returns whether anything a snapshot holds changed.
    @discardableResult
    mutating func apply(_ page: SessionEventPage, for spec: SessionEventsRequest.Spec) -> Bool {
        guard page.sessionID == sessionID else { return false }
        failures = 0
        unknownNotImplemented = 0
        clearIndexing()
        let before = (olderCursor, reachedStart)
        let heldBefore = replacing ? events : nil
        if spec.cursor == nil {
            if replacing { dropAllButLive() }
            if liveGap {
                liveGap = !liveKeys.isEmpty && !page.events.contains { liveKeys.contains($0.key) }
                restarting = true
            }
            let overlaps = page.events.contains { keys.contains($0.key) }
            if !loaded || restarting || (!overlaps && !events.isEmpty && !page.events.isEmpty) {
                olderCursor = page.nextCursor
                reachedStart = page.nextCursor == nil
            }
            loaded = true
            restarting = false
        }
        let countBefore = events.count
        var merged = merge(page.events.filter { !liveKeys.contains($0.key) && !liveRemoved.contains($0.key) })
        if let next = page.nextCursor, let oldest = page.events.min(by: Self.ordered), keys.contains(oldest.key) {
            pageCursors[oldest.key] = PageCursor(cursor: next, oldest: oldest)
        }
        if spec.cursor != nil {
            olderCursor = page.nextCursor
            reachedStart = page.nextCursor == nil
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
        if let heldBefore { merged = heldBefore != events }
        return merged || before.0 != olderCursor || before.1 != reachedStart
    }

    /// Merges one advance of the live stream. `opening`: it is the first of
    /// a stream opened without a cursor, which carries the session's recent
    /// events, or with `complete` all of them. Returns whether anything a
    /// snapshot holds changed.
    @discardableResult
    mutating func applyLive(_ advance: SessionLiveAdvance, opening: Bool, complete: Bool) -> Bool {
        let before = snapshot
        if opening {
            liveKeys = []
            liveRemoved = []
            if complete {
                // The whole session: nothing else held is still part of it.
                events = []
                keys = []
                pageCursors = [:]
                olderCursor = nil
                reachedStart = true
                restarting = false
                rewalking = false
                replacing = false
                liveGap = false
            } else if !advance.events.isEmpty, !advance.events.contains(where: { keys.contains($0.key) }) {
                // Nothing in common with the pages (or no page yet): what lies
                // between is read by paging down from the newest page.
                liveGap = true
                olderCursor = nil
                reachedStart = false
                restarting = true
                rewalking = true
            }
            loaded = loaded || complete || !advance.events.isEmpty
        }
        if !advance.removed.isEmpty {
            let gone = Set(advance.removed)
            liveRemoved.formUnion(gone)
            liveKeys.subtract(gone)
            if !keys.isDisjoint(with: gone) {
                keys.subtract(gone)
                events.removeAll { gone.contains($0.key) }
                pageCursors = pageCursors.filter { !gone.contains($0.key) }
            }
        }
        for event in advance.events {
            liveKeys.insert(event.key)
            liveRemoved.remove(event.key)
        }
        merge(advance.events)
        trimToCap()
        return snapshot != before
    }

    /// The live stream had to start over. What is held stays on screen until
    /// the next newest page replaces it.
    mutating func liveRestarted() {
        liveKeys = []
        liveRemoved = []
        liveGap = false
        replacing = true
    }

    /// Before a newest page replaces what is held: only events the live
    /// stream delivered since it started over are newer than the page.
    private mutating func dropAllButLive() {
        replacing = false
        events.removeAll { !liveKeys.contains($0.key) }
        keys = Set(events.map(\.key))
        pageCursors = [:]
        pagedBackCap = nil
        olderCursor = nil
        reachedStart = false
        restarting = true
        rewalking = false
        olderAutoLoadStopped = false
    }

    /// Records a failed read. A lost cursor restarts paging from the newest
    /// page; a final 501, or the third unknown 501 in a row, makes the store
    /// final; a transient 501 is retried like a 500. What is held stays.
    /// `older`: the read was for older history.
    mutating func failed(status: Int?, code: String, reason: String = "", older: Bool = false,
                         retryAfter: TimeInterval? = nil) {
        failures += 1
        if older { olderAutoLoadStopped = true }
        if SessionEventsRequest.indexing(status: status, code: code, reason: reason) {
            // Still being indexed: not a failure of the session, read again soon.
            indexing = true
            indexingRetries += 1
            indexingRetryAfter = retryAfter
            unknownNotImplemented = 0
            return
        }
        clearIndexing()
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

    private mutating func clearIndexing() {
        indexing = false
        indexingRetries = 0
        indexingRetryAfter = nil
    }

    /// Drops every event and cursor, keeping the failure count, so the chat
    /// shows nothing from a session this account may no longer read.
    mutating func forgetEvents() {
        events = []
        keys = []
        olderCursor = nil
        reachedStart = false
        loaded = false
        restarting = false
        restarts = 0
        olderAutoLoadStopped = false
        pagedBackCap = nil
        pageCursors = [:]
        rewalking = false
        liveKeys = []
        liveRemoved = []
        liveGap = false
        replacing = false
    }

    /// Drops the oldest events beyond `cap`. The older cursor pointed below
    /// the dropped events, so it becomes the cursor of the page that starts
    /// nearest above the new oldest event (reading it brings back a few held
    /// events, then what is below); without one, paging restarts from the
    /// newest page. Returns whether any went.
    @discardableResult
    private mutating func trimToCap() -> Bool {
        guard events.count > cap else { return false }
        let dropped = events.prefix(events.count - cap)
        for event in dropped {
            keys.remove(event.key)
            liveKeys.remove(event.key)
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
        var changed = false
        for event in incoming {
            if keys.contains(event.key) {
                guard let index = events.firstIndex(where: { $0.key == event.key }), events[index] != event else { continue }
                events[index] = event
            } else {
                keys.insert(event.key)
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
    /// While the live stream is connected, pages are only a safety net.
    static let liveInterval: TimeInterval = quietInterval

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
    /// least 2 minutes. An unavailable session has no timer. A session still
    /// being indexed (`indexingRetries` > 0) is read again after
    /// `retryAfter` (else 5 s), between 1 s and 60 s, and has no timer once
    /// `SessionEventsRequest.indexingRetryLimit` answers in a row said so.
    static func interval(newestEventAt newest: Date?, chatActivityAt chat: Date? = nil, now: Date, failures: Int,
                         unavailable: Bool = false, unknownNotImplemented: Int = 0,
                         indexingRetries: Int = 0, retryAfter: TimeInterval? = nil) -> TimeInterval? {
        guard !unavailable else { return nil }
        if indexingRetries > 0 {
            guard indexingRetries < SessionEventsRequest.indexingRetryLimit else { return nil }
            let asked = retryAfter ?? SessionEventsRequest.indexingDelay
            return min(max(asked, 1), SessionEventsRequest.indexingMaximumDelay)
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
