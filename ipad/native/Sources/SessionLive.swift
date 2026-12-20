import Foundation

/// A session's new events as they are stored, pushed by Cloud's
/// `GET /workspaces/:ws/reflex/sessions/:id/live` (server-sent events). The
/// chat still reads pages for history; this adds what happens after. Each
/// connection lasts about 30 seconds and the next resumes from a cursor, so
/// nothing is missed between two, and access is checked again every time.

/// One step of the live stream: events to merge by key, and keys that are gone.
struct SessionLiveAdvance: Equatable, Sendable {
    var events: [SessionEvent] = []
    var removed: [SessionEvent.Key] = []
}

/// One server-sent event of the live route.
enum SessionLiveFrame: Equatable, Sendable {
    /// The stream is open. `complete`: without a cursor, its first advance
    /// is the whole session.
    case ready(complete: Bool)
    /// Part of an advance; `cursor` is only on its last part.
    case events(SessionLiveAdvance, cursor: String?)
    /// The cursor is useless: stored events have to be read again.
    case resync
    /// The stream ended. `renew`: reconnect now.
    case end(renew: Bool, cursor: String?)

    /// The frame named `event`, nil for a name this build does not know.
    /// Throws when a known frame does not read: skipping it would lose events.
    static func decode(event: String, data: Data) throws -> SessionLiveFrame? {
        let decoder = JSONDecoder()
        switch event {
        case "ready":
            return .ready(complete: try decoder.decode(Ready.self, from: data).complete)
        case "events":
            let body = try decoder.decode(Events.self, from: data)
            return .events(
                SessionLiveAdvance(events: body.events.compactMap(\.event), removed: body.removed.map {
                    .init(source: $0.source, machineID: $0.machineId, kind: $0.kind, eventID: $0.eventId)
                }), cursor: body.cursor)
        case "resync":
            return .resync
        case "end":
            let body = try decoder.decode(End.self, from: data)
            return .end(renew: body.reason == "renew", cursor: body.cursor)
        default:
            return nil
        }
    }

    private struct Ready: Decodable { let complete: Bool }
    private struct Removed: Decodable { let machineId, source, kind, eventId: String }
    private struct Events: Decodable {
        let events: [SessionEventPage.LenientEvent]
        let removed: [Removed]
        let cursor: String?
    }
    private struct End: Decodable {
        let reason: String
        let cursor: String?
    }
}

/// Splits a byte stream into server-sent events. (`AsyncBytes.lines` drops
/// the empty lines that end each one.)
struct ServerSentEventParser {
    struct TooLarge: Error {}
    /// The most bytes one event may hold; the server sends about 256 KB, or
    /// one larger stored event.
    static let maximumBytes = 16 * 1024 * 1024

    private var line: [UInt8] = []
    private var event = ""
    private var data: [UInt8] = []
    private var hasData = false
    private var afterReturn = false

    /// Takes one byte; returns the event it completes, if any.
    mutating func push(_ byte: UInt8) throws -> (event: String, data: Data)? {
        // CRLF is one line ending.
        if byte == 0x0A, afterReturn {
            afterReturn = false
            return nil
        }
        afterReturn = byte == 0x0D
        guard byte == 0x0A || byte == 0x0D else {
            guard line.count + data.count < Self.maximumBytes else { throw TooLarge() }
            line.append(byte)
            return nil
        }
        defer { line.removeAll(keepingCapacity: true) }
        guard line.isEmpty else {
            field()
            return nil
        }
        defer {
            event = ""
            data = []
            hasData = false
        }
        return hasData ? (event, Data(data)) : nil
    }

    private mutating func field() {
        let colon = line.firstIndex(of: 0x3A) ?? line.endIndex
        var value = line[colon...].dropFirst()
        if value.first == 0x20 { value = value.dropFirst() }
        switch String(decoding: line[..<colon], as: UTF8.self) {
        case "event": event = String(decoding: value, as: UTF8.self)
        case "data":
            if hasData { data.append(0x0A) }
            data.append(contentsOf: value)
            hasData = true
        default: break // A comment or a field this route does not use.
        }
    }
}

/// Follows one session's live stream until it is cancelled or the server
/// says it cannot serve one; the chat then reads pages as before.
@MainActor
struct SessionLiveFollower {
    typealias Frames = AsyncThrowingStream<SessionLiveFrame, Error>

    static let firstRetry: TimeInterval = 1
    static let maximumRetry: TimeInterval = 30
    /// The longest Retry-After it waits out.
    static let longestWait: TimeInterval = 5 * 60

    /// Opens a stream from the cursor. A refusal throws `Refused`.
    let open: (_ cursor: String?) async throws -> Frames
    /// Merges one whole advance and remembers its cursor, together: a cursor
    /// kept without its events would skip them.
    let apply: (_ advance: SessionLiveAdvance, _ opening: Bool, _ complete: Bool, _ cursor: String) -> Void
    /// The position to resume from.
    let cursor: () -> String?
    /// Drops the position and reads the stored events again.
    let restart: () async -> Void
    let connected: (Bool) -> Void
    var now: () -> Date = { Date() }
    var sleep: (TimeInterval) async -> Void = { try? await Task.sleep(for: .seconds($0)) }

    struct Refused: Error {
        let status: Int
        var retryAfter: TimeInterval?
    }

    func run() async {
        defer { connected(false) }
        var retry = Self.firstRetry
        while !Task.isCancelled {
            let opened = now()
            var wait: TimeInterval = 0
            do {
                let start = cursor()
                var opening = start == nil, complete = false, renew = false
                var held = SessionLiveAdvance()
                frames: for try await frame in try await open(start) {
                    if Task.isCancelled { return }
                    switch frame {
                    case .ready(let whole):
                        complete = whole
                        connected(true)
                    case .events(let part, let cursor):
                        held.events += part.events
                        held.removed += part.removed
                        guard let cursor else { continue }
                        apply(held, opening, complete, cursor)
                        held = SessionLiveAdvance()
                        opening = false
                        retry = Self.firstRetry
                    case .resync:
                        await restart()
                        break frames
                    case .end(let again, _):
                        // Its cursor is the last advance's, already kept.
                        renew = again
                        break frames
                    }
                }
                // A stream that ends at once is not renewed in a tight loop.
                if renew, now().timeIntervalSince(opened) > Self.firstRetry { continue }
            } catch let refusal as Refused {
                switch refusal.status {
                case 409: await restart()
                case 404, 429, 502, 503, 504: break
                default: return
                }
                wait = min(refusal.retryAfter ?? 0, Self.longestWait)
            } catch is DecodingError {
                // The same cursor would bring the same frame back.
                await restart()
            } catch {
                // A dropped connection resumes from the last cursor.
            }
            if Task.isCancelled { return }
            connected(false)
            await sleep(max(wait, retry) * Double.random(in: 0.8...1.2))
            retry = min(retry * 2, Self.maximumRetry)
        }
    }

    /// The frames of an open response, read and decoded off the main actor.
    nonisolated static func frames<Bytes: AsyncSequence & Sendable>(_ bytes: Bytes) -> Frames where Bytes.Element == UInt8 {
        AsyncThrowingStream { continuation in
            let task = Task.detached {
                do {
                    var parser = ServerSentEventParser()
                    for try await byte in bytes {
                        guard let next = try parser.push(byte) else { continue }
                        if let frame = try SessionLiveFrame.decode(event: next.event, data: next.data) { continuation.yield(frame) }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}
