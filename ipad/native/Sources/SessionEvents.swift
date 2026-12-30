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

/// One page of a session's events.
struct SessionEventPage: Equatable, Sendable {
    let sessionID: String
    let events: [SessionEvent]
    /// The cursor for the next page in the requested order; nil on the last.
    let nextCursor: String?
    /// The body had no readable `nextCursor`, not even null: it does not say
    /// whether older events exist.
    var cursorMissing = false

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
    /// The change that last delivered each event.
    private var liveTouched: [SessionEvent.Key: Int] = [:]
    /// Events the stream removed, by the change that did: a page served from
    /// a slower index does not bring them back. A resync's page settles them.
    private var liveRemoved: [SessionEvent.Key: Int] = [:]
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
        olderCursor = snapshot.olderCursor
        reachedStart = snapshot.reachedStart && !snapshot.events.isEmpty
        startSaidByNewestPage = reachedStart
        loaded = true
        // A trimmed snapshot has no cursor: older paging restarts from the newest page.
        restarting = snapshot.olderCursor == nil && !reachedStart
        rewalking = restarting
        merge(snapshot.events)
    }

    var snapshot: SessionEventSnapshot {
        SessionEventSnapshot(sessionID: sessionID, events: events, olderCursor: olderCursor, reachedStart: reachedStart)
    }

    var newest: SessionEvent? { events.last }
    /// Older history may exist. With nothing held and no cursor there is
    /// nothing to be older than; the next newest page says.
    var hasOlder: Bool { loaded && !reachedStart && !unavailable && (olderCursor != nil || !events.isEmpty) }

    /// The request that reads the next older page: the newest page again
    /// when the cursor was lost, nil when the start was reached or the
    /// session is unavailable.
    var olderRequest: SessionEventsRequest.Spec? {
        guard hasOlder else { return nil }
        guard let olderCursor, !restarting else { return SessionEventsRequest.newest }
        return .init(order: .desc, limit: SessionEventsRequest.pageLimit, cursor: olderCursor)
    }

    /// Merges a page read with `spec`. A newest page sets the older cursor
    /// the first time, after a restart, and when it shares no event with
    /// what is held (a gap: older pages are read again and merge in), while
    /// the start is not known, and when it shows that older history arrived.
    /// `liveSequence`: the store's when the page was asked for; what the live
    /// stream changed since then stands. `resync`: the page replaces what is
    /// held in the time it covers, so events the server no longer has go.
    /// Returns whether anything a snapshot holds changed.
    @discardableResult
    mutating func apply(_ page: SessionEventPage, for spec: SessionEventsRequest.Spec,
                        liveSequence askedAt: Int? = nil, resync: Bool = false) -> Bool {
        guard page.sessionID == sessionID else { return false }
        let asked = askedAt ?? liveSequence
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
        var merged = false
        if resync, spec.cursor == nil {
            merged = dropMissing(from: page, oldest: pageOldest, whole: saysStart, asked: asked)
        }
        let countBefore = events.count
        let current = page.events.filter { event in
            let key = heldKey(for: event.key) ?? event.key
            return liveTouched[key, default: 0] <= asked && liveRemoved[key] == nil
        }
        if merge(current) { merged = true }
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
        return merged || before.0 != olderCursor || before.1 != reachedStart
    }

    /// Applies what the live stream delivered: new and revised events merge by
    /// key, removed ones go. Paging does not move. An event older than what is
    /// held is left to its page while older pages remain, so no gap shows.
    /// Returns whether anything a snapshot holds changed.
    @discardableResult
    mutating func applyLive(_ delta: SessionLiveDelta) -> Bool {
        let floor = reachedStart ? nil : events.lazy.compactMap(\.ts).first
        let incoming = delta.events.filter { event in
            guard let floor, let ts = event.ts, ts < floor else { return true }
            return heldKey(for: event.key) != nil
        }
        // Counted without a visible change too: a page asked for earlier may
        // hold an older revision.
        if !incoming.isEmpty || !delta.removed.isEmpty { liveSequence += 1 }
        var changed = merge(incoming)
        for event in incoming {
            let key = heldKey(for: event.key) ?? event.key
            liveTouched[key] = liveSequence
            liveRemoved[key] = nil
            liveRemoved[event.key] = nil
        }
        for key in delta.removed {
            liveRemoved[key] = liveSequence
            guard let held = heldKey(for: key) else { continue }
            liveRemoved[held] = liveSequence
            drop([held])
            changed = true
        }
        if trimToCap() { changed = true }
        return changed
    }

    /// Whether the stream names these events by other ids than the held ones:
    /// none is held, but one says the same thing at the same time as a held
    /// event. `/events` can be answered by a backend that numbers events its
    /// own way; merging both would show every event twice.
    func namesEventsDifferently(_ incoming: [SessionEvent]) -> Bool {
        guard !incoming.contains(where: { heldKey(for: $0.key) != nil }) else { return false }
        var contents: [Date: Set<String>] = [:]
        for event in events where !event.content.isEmpty {
            if let ts = event.ts { contents[ts, default: []].insert(event.content) }
        }
        return incoming.contains { event in
            guard let ts = event.ts else { return false }
            return contents[ts]?.contains(event.content) == true
        }
    }

    /// For a resync: drops the held events in the time `page` covers that it
    /// does not have, except what the stream delivered after it was asked for.
    private mutating func dropMissing(from page: SessionEventPage, oldest: SessionEvent?, whole: Bool, asked: Int) -> Bool {
        liveRemoved = liveRemoved.filter { $0.value > asked }
        guard let oldest else { return false }
        let present = Set(page.events.map { heldKey(for: $0.key) ?? $0.key })
        // Strictly newer: the page may have ended among events of one time.
        let start = oldest.ts ?? .distantPast
        let gone = Set(events.filter { event in
            (whole || (event.ts ?? .distantPast) > start) && !present.contains(event.key)
                && liveTouched[event.key, default: 0] <= asked
        }.map(\.key))
        guard !gone.isEmpty else { return false }
        drop(gone)
        return true
    }

    private mutating func drop(_ gone: Set<SessionEvent.Key>) {
        keys.subtract(gone)
        events.removeAll { gone.contains($0.key) }
        for key in gone {
            liveTouched[key] = nil
            pageCursors[key] = nil
        }
    }

    /// The key `key`'s event is held under. An event read without a machine
    /// id is the same event as the one that names its machine.
    private func heldKey(for key: SessionEvent.Key) -> SessionEvent.Key? {
        if keys.contains(key) { return key }
        if key.machineID.isEmpty {
            return events.last { $0.key.eventID == key.eventID && $0.key.kind == key.kind && $0.key.source == key.source }?.key
        }
        var unnamed = key
        unnamed.machineID = ""
        return keys.contains(unnamed) ? unnamed : nil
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
        keys = []
        olderCursor = nil
        reachedStart = false
        startSaidByNewestPage = false
        liveTouched = [:]
        liveRemoved = [:]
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
        for event in dropped { keys.remove(event.key) }
        events.removeFirst(dropped.count)
        pageCursors = pageCursors.filter { keys.contains($0.key) }
        liveTouched = liveTouched.filter { keys.contains($0.key) }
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
