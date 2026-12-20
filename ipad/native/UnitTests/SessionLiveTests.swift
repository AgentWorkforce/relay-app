import XCTest
@testable import AgentRelayiPad

@MainActor
final class SessionLiveTests: XCTestCase {
    // MARK: Fixtures

    private func event(_ id: String, _ second: Int, _ content: String? = nil) -> SessionEvent {
        SessionEvent(key: key(id), ts: Date(timeIntervalSince1970: 1_790_000_000 + Double(second)), kind: "session_event",
                     actorRole: "assistant", content: content ?? id)
    }
    private func key(_ id: String) -> SessionEvent.Key { .init(source: "codex", machineID: "m", kind: "session_event", eventID: id) }
    private func page(_ events: [SessionEvent], next: String? = nil) -> SessionEventPage {
        SessionEventPage(sessionID: "s1", events: events, nextCursor: next)
    }
    private func store(_ events: [SessionEvent], next: String? = nil) -> SessionEventStore {
        var store = SessionEventStore(sessionID: "s1")
        store.apply(page(events, next: next), for: SessionEventsRequest.newest)
        return store
    }
    private func contents(_ store: SessionEventStore) -> [String] { store.events.map(\.content) }
    private func parse(_ bytes: [UInt8]) throws -> [String] {
        var parser = ServerSentEventParser()
        return try bytes.compactMap { try parser.push($0) }.map { "\($0.event)=\(String(decoding: $0.data, as: UTF8.self))" }
    }

    // MARK: Frames

    func testTheParserTakesEveryLineEndingAndSkipsComments() throws {
        for eol in ["\n", "\r\n", "\r"] {
            let text = [": keep-alive", "", "event: events", "data: {\"t\":\"héllo\"}", "", "event:end", "data:{}", "", ""].joined(separator: eol)
            XCTAssertEqual(try parse(Array(text.utf8)), ["events={\"t\":\"héllo\"}", "end={}"])
        }
        XCTAssertEqual(try parse(Array("event: end\ndata: {}\n".utf8)), [], "an event cut off before its blank line is not one")
    }

    func testFramesReadAsTheServerSendsThem() throws {
        let body = """
        {"events":[{"eventId":"e1","machineId":"m","source":"codex","kind":"session_event","ts":"2026-12-20T10:00:00.000Z","content":"hi"}],\
        "removed":[{"machineId":"m","source":"codex","kind":"session_event","eventId":"gone"}],"cursor":"c1","storedAt":null}
        """
        guard case .events(let advance, let cursor)? = try SessionLiveFrame.decode(event: "events", data: Data(body.utf8)) else { return XCTFail("no events") }
        XCTAssertEqual(advance.events.map(\.key), [key("e1")])
        XCTAssertEqual(advance.removed, [key("gone")])
        XCTAssertEqual(cursor, "c1")
        XCTAssertEqual(try SessionLiveFrame.decode(event: "ready", data: Data(#"{"complete":true}"#.utf8)), .ready(complete: true))
        XCTAssertEqual(try SessionLiveFrame.decode(event: "end", data: Data(#"{"reason":"renew","cursor":"c2"}"#.utf8)), .end(renew: true, cursor: "c2"))
        XCTAssertEqual(try SessionLiveFrame.decode(event: "end", data: Data(#"{"reason":"unavailable"}"#.utf8)), .end(renew: false, cursor: nil))
        XCTAssertNil(try SessionLiveFrame.decode(event: "later", data: Data("{}".utf8)))
        XCTAssertThrowsError(try SessionLiveFrame.decode(event: "events", data: Data("{}".utf8)))
    }

    func testTheLivePathCarriesTheSourceAndCursorOnly() {
        let workspace = "00000000-0000-0000-0000-00000000000A"
        XCTAssertEqual(SessionEventsRequest.livePath(workspaceID: workspace, sessionID: "a/events?b", source: "co dex", cursor: "b96s1:x+/="),
                       "/workspaces/00000000-0000-0000-0000-00000000000a/reflex/sessions/a%2Fevents%3Fb/live?source=co%20dex&cursor=b96s1%3Ax%2B%2F%3D")
        XCTAssertEqual(SessionEventsRequest.livePath(workspaceID: workspace, sessionID: "s", source: "codex", cursor: nil),
                       "/workspaces/00000000-0000-0000-0000-00000000000a/reflex/sessions/s/live?source=codex")
        XCTAssertNil(SessionEventsRequest.livePath(workspaceID: workspace, sessionID: "s", source: "", cursor: nil))
        XCTAssertNil(SessionEventsRequest.livePath(workspaceID: "w", sessionID: "s", source: "codex", cursor: nil))
    }

    // MARK: The store

    func testLiveEventsReplaceRemoveAndAppend() {
        var held = store([event("a", 1), event("b", 2)], next: "older")
        held.applyLive(.init(events: [event("b", 2, "edited"), event("c", 3)]), opening: true, complete: false)
        XCTAssertEqual(contents(held), ["a", "edited", "c"])
        XCTAssertEqual(held.olderCursor, "older", "history paging goes on from where it was")
        XCTAssertFalse(held.liveGap)
        held.applyLive(.init(removed: [key("a")]), opening: false, complete: false)
        XCTAssertEqual(contents(held), ["edited", "c"])
        // The index is up to a minute behind: its page brings back neither.
        XCTAssertFalse(held.apply(page([event("a", 1), event("b", 2)], next: "older"), for: SessionEventsRequest.newest))
        XCTAssertEqual(contents(held), ["edited", "c"])
        held.applyLive(.init(events: [event("a", 4, "back")]), opening: false, complete: false)
        XCTAssertEqual(contents(held), ["edited", "c", "back"])
    }

    func testACompleteStreamIsTheWholeSession() {
        var held = store([event("stale", 1), event("b", 2)], next: "older")
        held.applyLive(.init(events: [event("b", 2), event("c", 3)]), opening: true, complete: true)
        XCTAssertEqual(contents(held), ["b", "c"])
        XCTAssertFalse(held.hasOlder)
        // A session the index does not know yet shows at once.
        var new = SessionEventStore(sessionID: "s1")
        new.failed(status: 404, code: "not_found")
        new.applyLive(.init(events: [event("a", 1)]), opening: true, complete: true)
        XCTAssertTrue(new.loaded)
        XCTAssertEqual(contents(new), ["a"])
        XCTAssertFalse(new.hasOlder)
    }

    func testAGapBeforeTheStreamIsReadByPagingDown() {
        var held = store([event("a", 1)])
        XCTAssertFalse(held.hasOlder)
        held.applyLive(.init(events: [event("y", 8), event("z", 9)]), opening: true, complete: false)
        XCTAssertTrue(held.liveGap)
        XCTAssertTrue(held.hasOlder)
        XCTAssertEqual(held.olderRequest, SessionEventsRequest.newest)
        // A page from an index that is still behind does not meet the stream.
        held.apply(page([event("a", 1)]), for: SessionEventsRequest.newest)
        XCTAssertTrue(held.liveGap)
        XCTAssertNil(held.snapshot.olderCursor)
        XCTAssertFalse(held.snapshot.reachedStart, "a restored copy knows it has a hole")
        held.apply(page([event("x", 7), event("y", 8)], next: "below x"), for: SessionEventsRequest.newest)
        XCTAssertFalse(held.liveGap)
        XCTAssertEqual(held.olderRequest?.cursor, "below x")
        held.apply(page([event("a", 1), event("m", 4)]), for: held.olderRequest!)
        XCTAssertEqual(contents(held), ["a", "m", "x", "y", "z"])
        XCTAssertFalse(held.hasOlder)
    }

    func testARestartReplacesWhatIsHeldWithTheNextPage() {
        var held = store([event("a", 1), event("b", 2)], next: "older")
        held.applyLive(.init(events: [event("b", 2), event("c", 3, "before")]), opening: true, complete: false)
        held.liveRestarted()
        XCTAssertEqual(contents(held), ["a", "b", "before"], "what is shown stays until the page is read")
        XCTAssertTrue(held.apply(page([event("b", 2), event("c", 3, "after")], next: "new older"), for: SessionEventsRequest.newest))
        XCTAssertEqual(contents(held), ["b", "after"])
        XCTAssertEqual(held.olderCursor, "new older")
        // A page read after the stream reopened keeps what the stream added.
        held.liveRestarted()
        held.applyLive(.init(events: [event("c", 3, "after"), event("d", 4)]), opening: true, complete: false)
        held.apply(page([event("b", 2, "b2"), event("c", 3, "behind")]), for: SessionEventsRequest.newest)
        XCTAssertEqual(contents(held), ["b2", "after", "d"])
    }

    func testLiveEventsStayUnderTheCap() {
        var held = store([event("a", 0)])
        held.applyLive(.init(events: (0...SessionEventStore.liveLimit).map { event("e\($0)", $0 + 1) } + [event("a", 0)]), opening: true, complete: false)
        XCTAssertEqual(held.events.count, SessionEventStore.liveLimit)
        XCTAssertEqual(held.newest?.content, "e\(SessionEventStore.liveLimit)")
        XCTAssertTrue(held.hasOlder)
    }

    // MARK: The follower

    /// Runs a follower over `streams`, each the frames of one connection or a refusal.
    private final class Run {
        var cursor: String?
        var opened: [String?] = []
        var log: [String] = []
        var waits: [TimeInterval] = []
        var clock = Date(timeIntervalSince1970: 0)
    }
    private func follow(_ streams: [Result<[SessionLiveFrame], Error>], from cursor: String? = nil) async -> Run {
        let run = Run()
        run.cursor = cursor
        var left = streams
        var follower = SessionLiveFollower(
            open: { cursor in
                run.opened.append(cursor)
                guard !left.isEmpty else { throw SessionLiveFollower.Refused(status: 501) }
                let frames = try left.removeFirst().get()
                run.clock += 30
                return SessionLiveFollower.Frames { continuation in
                    frames.forEach { continuation.yield($0) }
                    continuation.finish()
                }
            },
            apply: { advance, opening, complete, cursor in
                run.cursor = cursor
                run.log.append("\(advance.events.map(\.content).joined(separator: "+"))\(opening ? " opening" : "")\(complete ? " complete" : "")")
            },
            cursor: { run.cursor }, restart: { run.cursor = nil; run.log.append("restart") },
            connected: { run.log.append($0 ? "on" : "off") })
        follower.now = { run.clock }
        follower.sleep = { run.waits.append($0) }
        await follower.run()
        return run
    }

    func testARenewalResumesAtOnceFromTheLastAdvance() async {
        let run = await follow([
            .success([.ready(complete: true), .events(.init(events: [event("a", 1)]), cursor: nil), .events(.init(events: [event("b", 2)]), cursor: "c1"),
                      .events(.init(events: [event("cut", 3)]), cursor: nil), .end(renew: true, cursor: "c1")]),
            .success([.ready(complete: false), .events(.init(events: [event("cut", 3)]), cursor: "c2"), .end(renew: true, cursor: "c2")]),
        ])
        XCTAssertEqual(run.opened, [nil, "c1", "c2"])
        XCTAssertEqual(run.log, ["on", "a+b opening complete", "on", "cut", "off"], "one merge per advance, none of a part that was cut off")
        XCTAssertTrue(run.waits.isEmpty)
    }

    func testItStartsOverOnAResyncAndOnAFrameItCannotRead() async {
        let unreadable = DecodingError.dataCorrupted(.init(codingPath: [], debugDescription: ""))
        for first in [Result<[SessionLiveFrame], Error>.success([.ready(complete: false), .resync]), .failure(SessionLiveFollower.Refused(status: 409)), .failure(unreadable)] {
            let run = await follow([first], from: "c1")
            XCTAssertEqual(run.opened, ["c1", nil])
            XCTAssertEqual(run.log.filter { $0 == "restart" }.count, 1)
            XCTAssertEqual(run.waits.count, 1)
        }
    }

    func testItBacksOffWhileBusyAndStopsWhenRefused() async {
        let run = await follow([.failure(SessionLiveFollower.Refused(status: 429, retryAfter: 60)), .failure(URLError(.networkConnectionLost)),
                                .failure(SessionLiveFollower.Refused(status: 404)), .failure(SessionLiveFollower.Refused(status: 503, retryAfter: 9_999))], from: "c1")
        XCTAssertEqual(run.opened, ["c1", "c1", "c1", "c1", "c1"], "a drop or a busy server loses no position")
        XCTAssertEqual(run.waits.count, 4)
        for (wait, base) in zip(run.waits, [60, 2, 4, SessionLiveFollower.longestWait]) { XCTAssertEqual(wait, base, accuracy: base * 0.21) }
        for status in [400, 401, 403, 501] {
            let refused = await follow([.failure(SessionLiveFollower.Refused(status: status)), .success([.ready(complete: true)])])
            XCTAssertEqual(refused.opened.count, 1, "\(status)")
        }
    }

    func testBytesBecomeFramesAndABadFrameFails() async throws {
        func bytes(_ text: String) -> AsyncStream<UInt8> {
            AsyncStream { continuation in
                text.utf8.forEach { continuation.yield($0) }
                continuation.finish()
            }
        }
        var got: [SessionLiveFrame] = []
        for try await frame in SessionLiveFollower.frames(bytes("event: ready\ndata: {\"complete\":false}\n\n: keep-alive\n\nevent: resync\ndata: {\"reason\":\"x\"}\n\n")) { got.append(frame) }
        XCTAssertEqual(got, [.ready(complete: false), .resync])
        do {
            for try await _ in SessionLiveFollower.frames(bytes("event: events\ndata: {\n\n")) {}
            XCTFail("a frame that does not read must not be skipped")
        } catch { XCTAssertTrue(error is DecodingError) }
    }
}
