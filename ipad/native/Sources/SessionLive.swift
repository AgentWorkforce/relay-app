import Foundation

/// One frame of a session's live stream,
/// `GET /workspaces/:ws/reflex/sessions/:id/live?source=[&cursor=]`: server-sent
/// events, about 30 seconds a stream. The frames carry no `id:` or `retry:`
/// lines, so the app holds the cursor itself.
enum SessionLiveFrame: Equatable, Sendable {
    /// The stream is open.
    case ready(sessionID: String)
    /// New, revised and removed events. `cursor` resumes after them.
    case events(SessionLiveDelta, cursor: String?)
    /// What is held may be wrong: drop the cursor and read `/events` again.
    case resync(reason: String)
    /// The stream is over. `renew`: open the next one now.
    case end(reason: String, cursor: String?)

    /// The body cannot be read; the stream counts as disconnected.
    struct Malformed: Error, Equatable {}

    /// One dispatched message as a frame; nil for an event the app does not know.
    static func decode(event: String, data: Data) throws -> SessionLiveFrame? {
        guard ["ready", "events", "resync", "end"].contains(event) else { return nil }
        guard let body = try? JSONDecoder().decode(Body.self, from: data) else { throw Malformed() }
        let cursor = body.cursor.flatMap { $0.isEmpty ? nil : $0 }
        switch event {
        case "ready":
            return .ready(sessionID: body.sessionId ?? "")
        case "events":
            guard let events = body.events else { throw Malformed() }
            let delta = SessionLiveDelta(events: events.compactMap(\.event),
                                         removed: (body.removed ?? []).compactMap(\.key))
            return .events(delta, cursor: cursor)
        case "resync":
            return .resync(reason: body.reason ?? "")
        default:
            return .end(reason: body.reason ?? "", cursor: cursor)
        }
    }

    private struct Body: Decodable {
        let sessionId: String?
        let reason: String?
        let cursor: String?
        let events: [SessionEventPage.LenientEvent]?
        let removed: [RemovedKey]?

        enum CodingKeys: String, CodingKey { case sessionId, reason, cursor, events, removed }
        init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            sessionId = try? container.decode(String.self, forKey: .sessionId)
            reason = try? container.decode(String.self, forKey: .reason)
            cursor = try? container.decode(String.self, forKey: .cursor)
            events = try? container.decode([SessionEventPage.LenientEvent].self, forKey: .events)
            removed = try? container.decode([RemovedKey].self, forKey: .removed)
        }
    }

    private struct RemovedKey: Decodable {
        let key: SessionEvent.Key?

        enum CodingKeys: String, CodingKey { case source, machineId, kind, eventId }
        init(from decoder: Decoder) throws {
            guard let container = try? decoder.container(keyedBy: CodingKeys.self),
                  let id = try? container.decode(String.self, forKey: .eventId), !id.isEmpty else {
                key = nil
                return
            }
            func text(_ name: CodingKeys) -> String { (try? container.decode(String.self, forKey: name)) ?? "" }
            key = SessionEvent.Key(source: text(.source), machineID: text(.machineId), kind: text(.kind), eventID: id)
        }
    }
}

/// What one `events` frame changes.
struct SessionLiveDelta: Equatable, Sendable {
    var events: [SessionEvent] = []
    var removed: [SessionEvent.Key] = []
    var isEmpty: Bool { events.isEmpty && removed.isEmpty }
}

/// An incremental `text/event-stream` parser, fed bytes. Lines end in LF, CR
/// or CRLF; a line that starts with `:` is a keep-alive. (`AsyncBytes.lines`
/// cannot be used: it drops the blank lines that end each message.)
struct SessionLiveParser {
    /// The most one line or message may hold, well above the server's 1 MiB
    /// window; more is not a stream this app can read.
    static let maximumBytes = 16 * 1024 * 1024

    private var line: [UInt8] = []
    private var event = ""
    private var data: [UInt8] = []
    private var hasData = false
    private var afterCR = false

    /// Takes one byte; a frame when it ends a message the app knows.
    mutating func push(_ byte: UInt8) throws -> SessionLiveFrame? {
        if afterCR {
            afterCR = false
            if byte == 0x0A { return nil }
        }
        switch byte {
        case 0x0D:
            afterCR = true
            return try endLine()
        case 0x0A:
            return try endLine()
        default:
            guard line.count < Self.maximumBytes else { throw SessionLiveFrame.Malformed() }
            line.append(byte)
            return nil
        }
    }

    private mutating func endLine() throws -> SessionLiveFrame? {
        let ended = line
        line.removeAll(keepingCapacity: true)
        if ended.isEmpty {
            let (name, body, dispatches) = (event, data, hasData)
            event = ""
            data = []
            hasData = false
            return dispatches ? try SessionLiveFrame.decode(event: name, data: Data(body)) : nil
        }
        let colon = ended.firstIndex(of: 0x3A) ?? ended.endIndex
        let field = ended[..<colon]
        var value = colon < ended.endIndex ? ended[(colon + 1)...] : ended[ended.endIndex...]
        if value.first == 0x20 { value = value.dropFirst() }
        if field.elementsEqual("event".utf8) {
            event = String(decoding: value, as: UTF8.self)
        } else if field.elementsEqual("data".utf8) {
            guard data.count + value.count <= Self.maximumBytes else { throw SessionLiveFrame.Malformed() }
            if hasData { data.append(0x0A) }
            data.append(contentsOf: value)
            hasData = true
        }
        return nil
    }
}

/// The server's `Retry-After`: seconds, or an HTTP date.
enum RetryAfter {
    /// The longest wait taken from the server.
    static let maximum: TimeInterval = 60 * 60

    static func seconds(_ header: String?, now: Date = Date()) -> Int? {
        guard let value = header?.trimmingCharacters(in: .whitespaces), !value.isEmpty else { return nil }
        if let seconds = Int(value) { return max(seconds, 0) }
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(secondsFromGMT: 0)
        format.dateFormat = "EEE, dd MMM yyyy HH:mm:ss zzz"
        guard let date = format.date(from: value) else { return nil }
        return Int(min(max(date.timeIntervalSince(now), 0), 24 * 60 * 60).rounded(.up))
    }

    /// The wait a refused read must respect: only a 429 or 503 names one.
    static func wait(status: Int?, seconds: Int?) -> TimeInterval? {
        guard status == 429 || status == 503, let seconds else { return nil }
        return min(TimeInterval(max(seconds, 0)), maximum)
    }
}

/// The live request.
enum SessionLiveRequest {
    /// A harness name as the route accepts it.
    static func usableSource(_ source: String?) -> String? {
        guard let source,
              source.range(of: "\\A[A-Za-z0-9][A-Za-z0-9._-]{0,63}\\z", options: .regularExpression) != nil else { return nil }
        return source
    }

    static func path(workspaceID: String, sessionID: String, source: String, cursor: String?) -> String? {
        guard let source = usableSource(source),
              let events = SessionEventsRequest.path(workspaceID: workspaceID, sessionID: sessionID,
                                                     spec: SessionEventsRequest.newest),
              let end = events.range(of: "/events?", options: .backwards) else { return nil }
        var path = String(events[..<end.lowerBound])
        path += "/live?source=\(source)"
        if let cursor, !cursor.isEmpty {
            let query = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
            guard let encoded = cursor.addingPercentEncoding(withAllowedCharacters: query) else { return nil }
            path += "&cursor=\(encoded)"
        }
        return path
    }
}

/// The server refused to open the stream.
struct SessionLiveRefusal: Error, Equatable {
    let status: Int
    /// The server's `Retry-After`, in seconds.
    var retryAfter: Int?
}

/// An open stream. `cancel` closes the connection; calling it twice is fine.
struct SessionLiveStream: Sendable {
    let frames: AsyncThrowingStream<SessionLiveFrame, Error>
    var cancel: @Sendable () -> Void = {}

    /// Opens `request`, or throws `SessionLiveRefusal` for any answer but an
    /// event stream. Bytes are parsed off the main actor.
    static func open(_ request: URLRequest, session: URLSession = .shared) async throws -> SessionLiveStream {
        let (bytes, response) = try await session.bytes(for: request)
        let connection = bytes.task
        guard let http = response as? HTTPURLResponse else {
            connection.cancel()
            throw URLError(.badServerResponse)
        }
        guard http.statusCode == 200 else {
            connection.cancel()
            throw SessionLiveRefusal(status: http.statusCode,
                                     retryAfter: RetryAfter.seconds(http.value(forHTTPHeaderField: "Retry-After")))
        }
        guard http.value(forHTTPHeaderField: "Content-Type")?.lowercased().hasPrefix("text/event-stream") == true else {
            // A page from something in front of Cloud, not a stream.
            connection.cancel()
            throw SessionLiveRefusal(status: 502)
        }
        let frames = AsyncThrowingStream<SessionLiveFrame, Error> { continuation in
            let reader = Task.detached(priority: .userInitiated) {
                var parser = SessionLiveParser()
                do {
                    for try await byte in bytes {
                        if let frame = try parser.push(byte) { continuation.yield(frame) }
                    }
                    continuation.finish()
                } catch {
                    connection.cancel()
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in
                reader.cancel()
                connection.cancel()
            }
        }
        return SessionLiveStream(frames: frames, cancel: { connection.cancel() })
    }
}

/// When to open the next stream, from how the last one went.
struct SessionLivePolicy: Equatable, Sendable {
    enum Step: Equatable, Sendable {
        case wait(TimeInterval)
        /// The cursor no longer fits: read `/events` again, then open without it.
        case resync
        /// No stream for this session here; polling stands alone.
        case unsupported
        /// The sign-in was refused after a refresh.
        case signedOut
    }

    /// Waits after failures in a row.
    static let backoff: [TimeInterval] = [1, 2, 4, 8, 16, 30]
    /// Waits for a refusal that names none, from the stream's contract.
    static let defaultWaits: [Int: TimeInterval] = [404: 1, 409: 2, 503: 5]
    /// 404s or 502s in a row, before any stream opened, that end following:
    /// a server without the route, or a session this account cannot see.
    static let unopenedLimit = 8
    /// A renewal sooner than this after opening waits this long.
    static let minimumStream: TimeInterval = 1

    private(set) var cursor: String?
    /// The held events must be read again before the next stream.
    private(set) var owesResync = false
    private(set) var failures = 0
    /// A stream has opened at least once.
    private(set) var opened = false
    private var unopened = 0
    /// Resyncs in a row without an applied event between them.
    private(set) var resyncs = 0

    mutating func ready() {
        failures = 0
        unopened = 0
        opened = true
    }

    mutating func advanced(to cursor: String?, changed: Bool) {
        if changed { resyncs = 0 }
        if let cursor { self.cursor = cursor }
    }

    mutating func resynced() {
        cursor = nil
        owesResync = true
        resyncs += 1
    }

    mutating func resyncLanded() { owesResync = false }

    /// The wait before a resync's read: none for the first, then the backoff.
    var resyncWait: TimeInterval {
        resyncs < 2 ? 0 : Self.backoff[min(resyncs - 1, Self.backoff.count - 1)]
    }

    /// The stream broke, or ended without asking to be renewed: how long to wait.
    mutating func disconnected() -> TimeInterval {
        let wait = Self.backoff[min(failures, Self.backoff.count - 1)]
        failures += 1
        return wait
    }

    mutating func refused(_ refusal: SessionLiveRefusal) -> Step {
        switch refusal.status {
        case 401:
            return .signedOut
        case 400, 403, 501:
            return .unsupported
        case 409 where cursor != nil:
            resynced()
            return .resync
        case 404, 502:
            if !opened {
                unopened += 1
                if unopened >= Self.unopenedLimit { return .unsupported }
            }
        default:
            break
        }
        // The server's wait is the least; refusals that keep coming back off past it.
        let asked = refusal.retryAfter.map { min(TimeInterval(max($0, 0)), RetryAfter.maximum) }
        let least = asked ?? Self.defaultWaits[refusal.status] ?? 0
        return .wait(max(least, disconnected()))
    }
}

/// Follows one session's stream across renewals and failures, keeping the
/// cursor between runs, so a chat that comes back resumes where it left off.
/// `/events` stays the base: it is read before a stream without a cursor, and
/// again for a resync. While `connected` is false the chat polls.
@MainActor
final class SessionLiveFollower {
    enum Outcome: Equatable { case cancelled, unsupported, signedOut }

    struct Hooks {
        /// Opens a stream; throws `SessionLiveRefusal` when refused.
        var open: @MainActor (_ cursor: String?) async throws -> SessionLiveStream
        /// `/events` was read recently enough for a stream without a cursor
        /// to reach back to it.
        var baseIsFresh: @MainActor () -> Bool
        /// All held pages report Reader. A missing header is never proof.
        var baseAllowsLive: @MainActor () -> Bool
        /// Local protection overflow needs a new base, not a route refusal.
        var baseNeedsResync: @MainActor () -> Bool = { false }
        /// Reads the newest page of `/events`; whether it landed.
        var loadBase: @MainActor (_ resync: Bool) async -> Bool
        /// The wait after a base read that failed.
        var baseRetryDelay: @MainActor () -> TimeInterval
        /// Applies a delta. `opening`: the stream is replaying its recent window.
        /// False: the transcript can no longer accept live rows.
        var apply: @MainActor (_ delta: SessionLiveDelta, _ opening: Bool) -> Bool
        var connected: @MainActor (Bool) -> Void
        /// The client invalidates a run when its transcript backend changes.
        var isCurrent: @MainActor () -> Bool = { true }
        var sleep: @MainActor (TimeInterval) async -> Void = { try? await Task.sleep(for: .seconds($0)) }
        var now: @MainActor () -> Date = { Date() }
    }

    /// A stream without a cursor starts from a bounded window of recent
    /// activity; events read longer ago than this may not reach it.
    static let baseLifetime: TimeInterval = 30

    let sessionID: String
    let source: String?
    private(set) var retryAt: Date?
    private(set) var policy = SessionLivePolicy()

    init(sessionID: String, source: String? = nil, retryAt: Date? = nil) {
        self.sessionID = sessionID
        self.source = source
        self.retryAt = retryAt
    }

    /// Keep the deadline when cancellation interrupts a wait (closing a chat).
    private func pause(_ seconds: TimeInterval, _ hooks: Hooks) async {
        retryAt = hooks.now().addingTimeInterval(seconds)
        await hooks.sleep(seconds)
        if !Task.isCancelled { retryAt = nil }
    }

    private enum StreamEnd { case renew, disconnected, resync, stale, unsupported, cancelled }

    func run(_ hooks: Hooks) async -> Outcome {
        hooks.connected(false)
        if let retryAt {
            let remaining = retryAt.timeIntervalSince(hooks.now())
            if remaining > 0 { await hooks.sleep(remaining) }
            if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
            self.retryAt = nil
        }
        var needsBase = policy.cursor == nil && !hooks.baseIsFresh()
        while !Task.isCancelled && hooks.isCurrent() {
            if hooks.baseNeedsResync(), !policy.owesResync { policy.resynced() }
            if needsBase || policy.owesResync {
                if policy.owesResync, policy.resyncWait > 0 {
                    // Resyncs that keep coming: the chat polls meanwhile.
                    hooks.connected(false)
                    await pause(policy.resyncWait, hooks)
                    if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
                }
                let landed = await hooks.loadBase(policy.owesResync)
                if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
                guard landed else {
                    hooks.connected(false)
                    await pause(hooks.baseRetryDelay(), hooks)
                    continue
                }
                policy.resyncLanded()
                needsBase = false
            }
            guard hooks.baseAllowsLive() else {
                if hooks.baseNeedsResync() { policy.resynced(); continue }
                return .unsupported
            }
            // The previous stream ended. Poll while its replacement opens too.
            hooks.connected(false)
            let openedAt = hooks.now()
            let stream: SessionLiveStream
            do {
                stream = try await hooks.open(policy.cursor)
            } catch let refusal as SessionLiveRefusal {
                if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
                switch policy.refused(refusal) {
                case .resync: break
                case .unsupported: return .unsupported
                case .signedOut: return .signedOut
                case .wait(let seconds):
                    hooks.connected(false)
                    await pause(seconds, hooks)
                }
                continue
            } catch is CancellationError {
                // Closed, or the account or workspace changed while it opened.
                return .cancelled
            } catch {
                if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
                hooks.connected(false)
                await pause(policy.disconnected(), hooks)
                continue
            }
            let end = await read(stream, hooks)
            stream.cancel()
            switch end {
            case .cancelled: return .cancelled
            case .unsupported: return .unsupported
            case .resync: break
            case .stale: needsBase = true
            case .renew:
                if hooks.now().timeIntervalSince(openedAt) < SessionLivePolicy.minimumStream {
                    await pause(SessionLivePolicy.minimumStream, hooks)
                }
            case .disconnected:
                hooks.connected(false)
                await pause(policy.disconnected(), hooks)
            }
        }
        return .cancelled
    }

    private func rejectedBase(_ hooks: Hooks) -> StreamEnd {
        guard hooks.baseNeedsResync() else { return .unsupported }
        hooks.connected(false)
        policy.resynced()
        return .resync
    }

    private func read(_ stream: SessionLiveStream, _ hooks: Hooks) async -> StreamEnd {
        // Every connection must deliver a completed replay, even a renewal.
        var opening = policy.cursor == nil
        guard hooks.baseAllowsLive() else { return rejectedBase(hooks) }
        // Checked once a stream is open, not before every try: without a
        // stream to follow, nothing is read again just to retry.
        if opening, !hooks.baseIsFresh() { return .stale }
        do {
            for try await frame in stream.frames {
                if Task.isCancelled || !hooks.isCurrent() { return .cancelled }
                switch frame {
                case .ready(let id):
                    guard id.isEmpty || id == sessionID else { return .unsupported }
                    // Ready only acknowledges the connection. It promises no replay.
                case .events(let delta, let cursor):
                    guard hooks.baseAllowsLive() else { return rejectedBase(hooks) }
                    if !delta.isEmpty, !hooks.apply(delta, opening) { return rejectedBase(hooks) }
                    policy.advanced(to: cursor, changed: !delta.isEmpty)
                    // The cursor comes on the last frame of the opening.
                    if cursor != nil {
                        opening = false
                        policy.ready()
                        hooks.connected(true)
                    }
                case .resync:
                    hooks.connected(false)
                    policy.resynced()
                    return .resync
                case .end(let reason, let cursor):
                    hooks.connected(false)
                    policy.advanced(to: cursor, changed: false)
                    return reason == "renew" ? .renew : .disconnected
                }
            }
        } catch {
            return Task.isCancelled || !hooks.isCurrent() ? .cancelled : .disconnected
        }
        return Task.isCancelled || !hooks.isCurrent() ? .cancelled : .disconnected
    }
}
