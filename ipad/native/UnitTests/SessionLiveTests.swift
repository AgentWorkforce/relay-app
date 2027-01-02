import XCTest
@testable import AgentRelayiPad

private let base = Date(timeIntervalSince1970: 1_790_000_000)

private func event(_ id: String, at seconds: TimeInterval, content: String? = nil, machine: String = "m1",
                   source: String = "codex") -> SessionEvent {
    SessionEvent(key: .init(source: source, machineID: machine, kind: "assistant", eventID: id),
                 ts: base.addingTimeInterval(seconds), kind: "assistant", actorRole: "assistant", content: content ?? "text \(id)")
}

private func page(_ events: [SessionEvent], next: String?, cursorMissing: Bool = false) -> SessionEventPage {
    SessionEventPage(sessionID: "s1", events: events, nextCursor: next, cursorMissing: cursorMissing, backend: .reader)
}

private func ids(_ store: SessionEventStore) -> [String] { store.events.map(\.key.eventID) }

/// The stream's wire format, request and waits.
final class SessionLiveProtocolTests: XCTestCase {
    private func frames(_ text: String) throws -> [SessionLiveFrame] {
        var parser = SessionLiveParser()
        return try text.utf8.compactMap { try parser.push($0) }
    }

    func testParsesFramesInEveryLineEnding() throws {
        let text = ": keep-alive\n\nevent: ready\ndata: {\"sessionId\":\"s1\",\"source\":\"codex\",\"complete\":true}\n\n"
            + "event: events\ndata: {\"events\":[{\"eventId\":\"e1\",\"kind\":\"assistant\",\"machineId\":\"m1\",\"source\":\"codex\","
            + "\"ts\":\"2026-11-20T10:00:00.123Z\",\"content\":\"héllo\"}],\n"
            + "data: \"removed\":[{\"machineId\":\"m1\",\"source\":\"codex\",\"kind\":\"assistant\",\"eventId\":\"e0\"},{\"kind\":\"x\"}],\"cursor\":\"c1\"}\n\n"
            + "event:end\ndata:{\"reason\":\"renew\",\"cursor\":\"c2\"}\n\n"
        for ending in ["\n", "\r\n", "\r"] {
            let parsed = try frames(text.replacingOccurrences(of: "\n", with: ending))
            XCTAssertEqual(parsed.count, 3)
            XCTAssertEqual(parsed.first, .ready(sessionID: "s1"))
            guard case .events(let delta, let cursor) = parsed[1] else { return XCTFail("no events frame") }
            XCTAssertEqual(cursor, "c1")
            XCTAssertEqual(delta.events.map(\.key), [.init(source: "codex", machineID: "m1", kind: "assistant", eventID: "e1")])
            XCTAssertEqual(delta.events.first?.content, "héllo")
            XCTAssertEqual(delta.removed, [.init(source: "codex", machineID: "m1", kind: "assistant", eventID: "e0")])
            XCTAssertEqual(parsed.last, .end(reason: "renew", cursor: "c2"))
        }
    }

    func testUnknownAndUnfinishedMessagesAreIgnoredAndBadOnesThrow() throws {
        XCTAssertEqual(try frames("event: later\ndata: not json\n\ndata: {}\n\nevent: ready\n\nevent: ready\ndata: {}\n"), [])
        XCTAssertEqual(try frames("event: resync\ndata: {\"reason\":\"live_busy\"}\n\n"), [.resync(reason: "live_busy")])
        for bad in ["event: events\ndata: {\"events\":\n\n", "event: events\ndata: {}\n\n", "event: ready\ndata: []\n\n"] {
            XCTAssertThrowsError(try frames(bad))
        }
    }

    func testLiveRequestPath() {
        let ws = "9F1C2D3E-4B5A-4C6D-8E7F-901234567890"
        XCTAssertEqual(SessionLiveRequest.path(workspaceID: ws, sessionID: "s 1/x", source: "codex", cursor: nil),
                       "/workspaces/9f1c2d3e-4b5a-4c6d-8e7f-901234567890/reflex/sessions/s%201%2Fx/live?source=codex")
        XCTAssertEqual(SessionLiveRequest.path(workspaceID: ws, sessionID: "s1", source: "claude", cursor: "a+b/c="),
                       "/workspaces/9f1c2d3e-4b5a-4c6d-8e7f-901234567890/reflex/sessions/s1/live?source=claude&cursor=a%2Bb%2Fc%3D")
        for source in ["", "../x", "a b", "-codex", "codex\n", String(repeating: "a", count: 65)] {
            XCTAssertNil(SessionLiveRequest.path(workspaceID: ws, sessionID: "s1", source: source, cursor: nil), source)
        }
        XCTAssertNil(SessionLiveRequest.path(workspaceID: "nope", sessionID: "s1", source: "codex", cursor: nil))
        XCTAssertNil(SessionLiveRequest.path(workspaceID: ws, sessionID: "..", source: "codex", cursor: nil))
    }

    func testRetryAfterReadsSecondsAndDates() {
        XCTAssertEqual(RetryAfter.seconds("7"), 7)
        XCTAssertEqual(RetryAfter.seconds(" 7 "), 7)
        XCTAssertEqual(RetryAfter.seconds("-3"), 0)
        XCTAssertNil(RetryAfter.seconds(nil))
        XCTAssertNil(RetryAfter.seconds("soon"))
        let now = Date(timeIntervalSince1970: 784_111_777) // Sun, 06 Nov 1994 08:49:37 GMT
        XCTAssertEqual(RetryAfter.seconds("Sun, 06 Nov 1994 08:50:07 GMT", now: now), 30)
        XCTAssertEqual(RetryAfter.seconds("Sun, 06 Nov 1994 08:49:00 GMT", now: now), 0, "a past date is no wait")
        XCTAssertEqual(RetryAfter.wait(status: 429, seconds: 40), 40)
        XCTAssertEqual(RetryAfter.wait(status: 503, seconds: 99_999), RetryAfter.maximum)
        XCTAssertNil(RetryAfter.wait(status: 500, seconds: 40))
        XCTAssertNil(RetryAfter.wait(status: 429, seconds: nil))
    }

    func testRefusalsHonorRetryAfterAndBackOffPastIt() {
        for status in [429, 503] {
            var policy = SessionLivePolicy()
            XCTAssertEqual(policy.refused(.init(status: status, retryAfter: 12)), .wait(12), "\(status)")
            XCTAssertEqual(policy.refused(.init(status: status, retryAfter: 1)), .wait(2), "the backoff is longer: \(status)")
        }
        var policy = SessionLivePolicy()
        XCTAssertEqual(policy.refused(.init(status: 503)), .wait(5), "the contract's wait when none is named")
        let waits = (0..<7).map { _ in policy.disconnected() }
        XCTAssertEqual(waits, [2, 4, 8, 16, 30, 30, 30])
        policy.ready()
        XCTAssertEqual(policy.disconnected(), 1, "an open stream resets the backoff")
    }

    func testRefusalsThatEndFollowing() {
        for status in [400, 403, 501] {
            var policy = SessionLivePolicy()
            XCTAssertEqual(policy.refused(.init(status: status)), .unsupported)
        }
        var signedOut = SessionLivePolicy()
        XCTAssertEqual(signedOut.refused(.init(status: 401)), .signedOut)
        // A server without the route: given up after a few tries.
        var absent = SessionLivePolicy()
        for _ in 1..<SessionLivePolicy.unopenedLimit { XCTAssertNotEqual(absent.refused(.init(status: 404)), .unsupported) }
        XCTAssertEqual(absent.refused(.init(status: 404)), .unsupported)
        // Once a stream has opened, a 404 is retried for good; so is a busy server.
        var opened = SessionLivePolicy()
        opened.ready()
        for _ in 0..<20 { XCTAssertNotEqual(opened.refused(.init(status: 404)), .unsupported) }
        var busy = SessionLivePolicy()
        for _ in 0..<20 { XCTAssertNotEqual(busy.refused(.init(status: 503)), .unsupported) }
        // A 409 with a cursor means the cursor is lost; without one it is a wait.
        var lost = SessionLivePolicy()
        XCTAssertEqual(lost.refused(.init(status: 409, retryAfter: 2)), .wait(2))
        lost.advanced(to: "c1", changed: true)
        XCTAssertEqual(lost.refused(.init(status: 409)), .resync)
        XCTAssertNil(lost.cursor)
        XCTAssertTrue(lost.owesResync)
    }
}

/// What the event store does with streamed events and the pages beside them.
final class SessionLiveStoreTests: XCTestCase {
    private func store(_ events: [SessionEvent], next: String?) -> SessionEventStore {
        var store = SessionEventStore(sessionID: "s1")
        store.apply(page(events, next: next), for: SessionEventsRequest.newest)
        return store
    }

    // MARK: The start of history

    func testAnEmptyNewSessionDoesNotReachTheStart() throws {
        var store = store([], next: nil)
        XCTAssertTrue(store.loaded)
        XCTAssertFalse(store.reachedStart, "an empty page says nothing about the start")
        XCTAssertFalse(store.snapshot.reachedStart)
        XCTAssertFalse(store.hasOlder, "nothing to load before the first event")
        // The session's history arrives, longer than one page.
        store.apply(page([event("8", at: 80), event("9", at: 90)], next: "c1"), for: SessionEventsRequest.newest)
        XCTAssertFalse(store.reachedStart)
        XCTAssertTrue(store.hasOlder)
        XCTAssertEqual(store.olderRequest?.cursor, "c1")
        store.apply(page([event("1", at: 10)], next: nil), for: try XCTUnwrap(store.olderRequest))
        XCTAssertTrue(store.reachedStart)
        XCTAssertEqual(ids(store), ["1", "8", "9"])
    }

    func testStreamedEventsInAnEmptySessionLeaveTheStartUnknown() {
        var store = store([], next: nil)
        store.applyLive(.init(events: [event("9", at: 90)]))
        XCTAssertFalse(store.reachedStart)
        XCTAssertEqual(store.olderRequest, SessionEventsRequest.newest, "the newest page finds where older history is")
        // That page overlaps the streamed event and still sets the cursor.
        store.apply(page([event("8", at: 80), event("9", at: 90)], next: "c1"), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.olderRequest?.cursor, "c1")
        // Or it confirms the start.
        var short = self.store([], next: nil)
        short.applyLive(.init(events: [event("9", at: 90)]))
        short.apply(page([event("9", at: 90)], next: nil), for: SessionEventsRequest.newest)
        XCTAssertTrue(short.reachedStart)
    }

    func testABodyWithoutANextCursorDoesNotConfirmTheStart() throws {
        func decoded(_ cursor: String) throws -> SessionEventPage {
            try SessionEventPage.decode(Data(#"{"sessionId":"s1"\#(cursor),"events":[{"eventId":"e1","ts":"2026-11-20T10:00:00Z"}]}"#.utf8),
                                        sessionID: "s1")
        }
        for (cursor, reached) in [(#","nextCursor":null"#, true), ("", false), (#","nextCursor":7"#, false), (#","nextCursor":"""#, false)] {
            var store = SessionEventStore(sessionID: "s1")
            store.apply(try decoded(cursor), for: SessionEventsRequest.newest)
            XCTAssertEqual(store.reachedStart, reached, cursor)
        }
    }

    func testOlderHistoryThatArrivesLaterReopensPaging() {
        var store = store([event("5", at: 50), event("6", at: 60)], next: nil)
        XCTAssertTrue(store.reachedStart)
        // The same page now has older events behind it.
        store.apply(page([event("5", at: 50), event("6", at: 60)], next: "older"), for: SessionEventsRequest.newest)
        XCTAssertFalse(store.reachedStart)
        XCTAssertEqual(store.olderRequest?.cursor, "older")
    }

    func testAGrowingSessionAndAFullLastPageKeepTheStart() throws {
        // The newest page moved on past the held start: nothing arrived below it.
        var growing = store([event("1", at: 10), event("2", at: 20)], next: nil)
        growing.apply(page([event("2", at: 20), event("3", at: 30)], next: "c"), for: SessionEventsRequest.newest)
        XCTAssertTrue(growing.reachedStart)
        // A page that is exactly full names a cursor with nothing behind it;
        // once followed, later polls do not reopen paging.
        var full = store([event("1", at: 10), event("2", at: 20)], next: "c")
        full.apply(page([], next: nil), for: try XCTUnwrap(full.olderRequest))
        XCTAssertTrue(full.reachedStart)
        full.apply(page([event("1", at: 10), event("2", at: 20)], next: "c"), for: SessionEventsRequest.newest)
        XCTAssertTrue(full.reachedStart)
    }

    func testACachedEmptyStartIsNotTrusted() {
        let store = SessionEventStore(snapshot: .init(sessionID: "s1", events: [], olderCursor: nil, reachedStart: true))
        XCTAssertFalse(store.reachedStart)
    }

    // MARK: Merging

    func testStreamAndPollsMergeByEventIDInOrder() {
        var store = store([event("1", at: 10), event("2", at: 20)], next: "c1")
        // The stream opens by sending recent events again, with new ones.
        XCTAssertTrue(store.applyLive(.init(events: [event("4", at: 40), event("2", at: 20), event("3", at: 30)])))
        XCTAssertEqual(ids(store), ["1", "2", "3", "4"])
        XCTAssertFalse(store.applyLive(.init(events: [event("4", at: 40)])), "sent twice, held once")
        // A poll after the stream dropped repeats them and adds one.
        store.apply(page([event("5", at: 50), event("4", at: 40), event("3", at: 30)], next: "c9"), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["1", "2", "3", "4", "5"])
        XCTAssertEqual(store.olderCursor, "c1", "paging stays where it was")
        // A revision replaces its event.
        XCTAssertTrue(store.applyLive(.init(events: [event("3", at: 30, content: "edited")])))
        XCTAssertEqual(store.events[2].content, "edited")
        XCTAssertEqual(store.events.count, 5)
    }

    func testDedupeUsesTheCompleteBackendLocalKey() {
        var store = store([event("1", at: 10, machine: "")], next: nil)
        store.applyLive(.init(events: [event("1", at: 10, machine: "m1"), event("1", at: 10, machine: "m2"),
                                       event("1", at: 10, machine: "m1", source: "claude")]))
        XCTAssertEqual(store.events.count, 4, "machine and source are part of the row identity")
        store.apply(page([event("1", at: 10, machine: "m1")], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.events.count, 4, "repeated keys are still deduplicated")
    }

    func testAPageAskedForBeforeAStreamedChangeDoesNotUndoIt() {
        var store = store([event("1", at: 10), event("2", at: 20)], next: "c1")
        let asked = store.liveSequence
        store.applyLive(.init(events: [event("2", at: 20, content: "new")], removed: [event("1", at: 10).key]))
        store.apply(page([event("1", at: 10), event("2", at: 20)], next: "c1"), for: SessionEventsRequest.newest, liveSequence: asked)
        XCTAssertEqual(ids(store), ["2"])
        XCTAssertEqual(store.events[0].content, "new")
        // A slower page asked for later cannot overwrite the stream either.
        store.apply(page([event("1", at: 10), event("2", at: 20, content: "newer")], next: "c1"), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["2"])
        XCTAssertEqual(store.events[0].content, "new")
    }

    func testAnEventBelowWhatIsHeldIsLeftToItsPage() throws {
        var store = store([event("8", at: 80), event("9", at: 90)], next: "c1")
        XCTAssertTrue(store.applyLive(.init(events: [event("3", at: 30)])), "the pending revision is persisted without displaying a gap")
        XCTAssertEqual(ids(store), ["8", "9"], "no gap shows")
        store.apply(page([event("3", at: 30), event("4", at: 40)], next: nil), for: try XCTUnwrap(store.olderRequest))
        XCTAssertEqual(ids(store), ["3", "4", "8", "9"])
        // With the start held, an older event has no page to come in.
        XCTAssertTrue(store.applyLive(.init(events: [event("2", at: 20)])))
        XCTAssertEqual(ids(store), ["2", "3", "4", "8", "9"])
    }

    func testAResyncPageReplacesTheTimeItCovers() {
        var store = store([event("1", at: 10), event("2", at: 20), event("3", at: 30)], next: "c1")
        store.applyLive(.init(events: [event("4", at: 40)]))
        let asked = store.liveSequence
        store.applyLive(.init(events: [event("5", at: 50)]))
        XCTAssertTrue(store.apply(page([event("2", at: 20), event("4", at: 40)], next: "c2"), for: SessionEventsRequest.newest,
                                  liveSequence: asked, resync: true))
        XCTAssertEqual(ids(store), ["1", "2", "4", "5"], "3 is gone; 1 is older than the page, 5 newer than the request")
        // An ordinary poll never drops what a page lacks.
        store.apply(page([event("5", at: 50), event("2", at: 20)], next: "c2"), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["1", "2", "4", "5"])
    }

    func testStreamedEventsRespectTheLiveCap() {
        var store = store([event("0", at: 0)], next: "c1")
        let many = (1...SessionEventStore.liveLimit + 50).map { event("e\($0)", at: TimeInterval($0)) }
        store.applyLive(.init(events: many))
        XCTAssertEqual(store.events.count, SessionEventStore.liveLimit)
        XCTAssertEqual(store.events.last?.key.eventID, "e\(SessionEventStore.liveLimit + 50)")
        XCTAssertTrue(store.hasOlder)
    }

    func testFallbackReplacesRowsEvenWhenOneIDStillOverlaps() {
        var store = store([event("r1", at: 10), event("shared", at: 20)], next: "reader-cursor")
        var fallback = page([event("h1", at: 10, content: "text r1"), event("shared", at: 20)], next: "history-cursor")
        fallback.backend = .history
        store.apply(fallback, for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["h1", "shared"])
        XCTAssertEqual(store.olderCursor, "history-cursor")
        XCTAssertFalse(store.acceptsLive)
        XCTAssertFalse(store.applyLive(.init(events: [event("r1", at: 10)])))
        store.apply(page([event("r1", at: 10)], next: "new-reader"), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["r1"])
        XCTAssertTrue(store.acceptsLive)
        XCTAssertEqual(store.olderCursor, "new-reader")
    }

    func testAnOlderPageFromAnotherBackendDropsRowsAndRestartsCursors() throws {
        var store = store([event("r9", at: 90)], next: "reader-cursor")
        var fallback = page([event("h1", at: 10)], next: "history-cursor")
        fallback.backend = .history
        store.apply(fallback, for: try XCTUnwrap(store.olderRequest))
        XCTAssertEqual(ids(store), ["h1"])
        XCTAssertNil(store.olderCursor, "the previous chain cannot continue")
        XCTAssertFalse(store.acceptsLive)
        var newest = page([event("h9", at: 90)], next: "history-newest")
        newest.backend = .history
        store.apply(newest, for: SessionEventsRequest.newest)
        XCTAssertEqual(store.olderRequest?.cursor, "history-newest")
        XCTAssertEqual(ids(store), ["h1", "h9"])
    }

    func testMissingOrUnrecognizedHeaderDisablesLiveEvenForEmptyPages() {
        for header in [nil, "history", "Reader", "unknown"] as [String?] {
            XCTAssertEqual(SessionEventsBackend(header: header), .history)
            var store = SessionEventStore(sessionID: "s1")
            var unknown = page([], next: nil)
            unknown.backend = SessionEventsBackend(header: header)
            store.apply(unknown, for: SessionEventsRequest.newest)
            XCTAssertFalse(store.acceptsLive)
            XCTAssertFalse(store.applyLive(.init(events: [event("1", at: 10)])))
            XCTAssertTrue(store.events.isEmpty)
        }
        XCTAssertEqual(SessionEventsBackend(header: "reader"), .reader)
    }

    func testLaggingOrdinaryPollsCannotUndoLiveEditsOrTombstones() {
        var store = store([event("1", at: 10), event("2", at: 20)], next: "c")
        store.applyLive(.init(events: [event("2", at: 20, content: "live edit")], removed: [event("1", at: 10).key]))
        for _ in 0..<3 {
            store.apply(page([event("1", at: 10), event("2", at: 20)], next: nil),
                        for: SessionEventsRequest.newest, liveSequence: store.liveSequence)
            XCTAssertEqual(ids(store), ["2"])
            XCTAssertEqual(store.events.first?.content, "live edit")
        }
        store.applyLive(.init(events: [event("1", at: 10, content: "restored live")]))
        XCTAssertEqual(ids(store), ["1", "2"])
    }

    func testResyncReplacesEarlierLiveRevisionsAndRemovesStaleLiveRows() {
        var store = store([event("1", at: 10), event("2", at: 20)], next: "c")
        store.applyLive(.init(events: [event("1", at: 10, content: "live v2"), event("3", at: 30)]))
        let asked = store.liveSequence
        store.apply(page([event("1", at: 10, content: "resync v3"), event("2", at: 20)], next: nil),
                    for: SessionEventsRequest.newest, liveSequence: asked, resync: true)
        XCTAssertEqual(ids(store), ["1", "2"])
        XCTAssertEqual(store.events.first?.content, "resync v3")
        // The resync's acknowledged deletion/revision survives another lagging poll.
        store.apply(page([event("1", at: 10), event("3", at: 30)], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["1", "2"])
        XCTAssertEqual(store.events.first?.content, "resync v3")
    }

    func testResyncAcknowledgesOldTombstonesButKeepsConcurrentLiveChanges() {
        var store = store([event("1", at: 10), event("2", at: 20)], next: "c")
        store.applyLive(.init(removed: [event("1", at: 10).key]))
        let asked = store.liveSequence
        store.applyLive(.init(events: [event("2", at: 20, content: "concurrent"), event("3", at: 30)]))
        store.apply(page([event("1", at: 10, content: "restored by resync"), event("2", at: 20)], next: nil),
                    for: SessionEventsRequest.newest, liveSequence: asked, resync: true)
        XCTAssertEqual(ids(store), ["1", "2", "3"])
        XCTAssertEqual(store.events[0].content, "restored by resync")
        XCTAssertEqual(store.events[1].content, "concurrent")
    }

    func testAnEmptyResyncRemovesOldRowsButDoesNotClaimTheStart() {
        var store = store([event("1", at: 10)], next: nil)
        store.applyLive(.init(events: [event("2", at: 20)]))
        store.apply(page([], next: nil), for: SessionEventsRequest.newest, resync: true)
        XCTAssertTrue(store.events.isEmpty)
        XCTAssertFalse(store.reachedStart)
        // An old index repeating deleted rows cannot pin a false empty start.
        store.apply(page([event("1", at: 10)], next: nil), for: SessionEventsRequest.newest)
        XCTAssertTrue(store.events.isEmpty)
        XCTAssertFalse(store.reachedStart)
        store.apply(page([event("3", at: 30)], next: "older"), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.olderCursor, "older")
    }

    func testOlderPageUsesBufferedUnloadedRevisionsIncludingAfterSnapshotRestore() throws {
        var store = store([event("8", at: 80), event("9", at: 90)], next: "older")
        XCTAssertTrue(store.applyLive(.init(events: [event("1", at: 10, content: "edit v2")])))
        store.applyLive(.init(events: [event("1", at: 10, content: "edit v3")]))
        XCTAssertEqual(ids(store), ["8", "9"], "no isolated old row creates a gap")
        // A newest-page resync cannot acknowledge mutations outside its window.
        store.apply(page([event("8", at: 80), event("9", at: 90)], next: "older"),
                    for: SessionEventsRequest.newest, resync: true)
        let encoded = try JSONEncoder().encode(store.snapshot)
        var restored = SessionEventStore(snapshot: try JSONDecoder().decode(SessionEventSnapshot.self, from: encoded))
        restored.apply(page([event("1", at: 10)], next: nil), for: try XCTUnwrap(restored.olderRequest))
        XCTAssertEqual(ids(restored), ["1", "8", "9"])
        XCTAssertEqual(restored.events.first?.content, "edit v3")
    }

    func testFirstPollAfterSnapshotRestorePreservesLiveEditsAndDeletions() throws {
        var store = store([event("1", at: 10), event("2", at: 20)], next: nil)
        store.applyLive(.init(events: [event("2", at: 20, content: "persisted edit")], removed: [event("1", at: 10).key]))
        let encoded = try JSONEncoder().encode(store.snapshot)
        var restored = SessionEventStore(snapshot: try JSONDecoder().decode(SessionEventSnapshot.self, from: encoded))
        restored.apply(page([event("1", at: 10), event("2", at: 20)], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(restored), ["2"])
        XCTAssertEqual(restored.events.first?.content, "persisted edit")
        restored.apply(page([event("1", at: 10), event("2", at: 20, content: "authoritative")], next: nil),
                       for: SessionEventsRequest.newest, liveSequence: restored.liveSequence, resync: true)
        XCTAssertEqual(ids(restored), ["1", "2"])
        XCTAssertEqual(restored.events.last?.content, "authoritative")
    }

    func testResyncFallbackDoesNotFreezeHistoryPollingRevisions() {
        var store = store([event("reader", at: 10)], next: nil)
        var fallback = page([event("history", at: 10)], next: nil)
        fallback.backend = .history
        store.apply(fallback, for: SessionEventsRequest.newest, resync: true)
        fallback = page([event("history", at: 10, content: "new history revision")], next: nil)
        fallback.backend = .history
        store.apply(fallback, for: SessionEventsRequest.newest)
        XCTAssertEqual(ids(store), ["history"])
        XCTAssertEqual(store.events.first?.content, "new history revision")
    }

    func testUnchangedReplayAllowsNewerPollContentButActualEditsStayProtected() {
        let original = event("1", at: 10)
        var store = store([original], next: nil)
        XCTAssertFalse(store.applyLive(.init(events: [original])))
        XCTAssertNil(store.snapshot.mutations)
        store.apply(page([event("1", at: 10, content: "new poll revision")], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.events.first?.content, "new poll revision")
        store.applyLive(.init(events: [event("1", at: 10, content: "actual live edit")]))
        store.apply(page([original], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.events.first?.content, "actual live edit")
        store.applyLive(.init(removed: [original.key]))
        store.apply(page([original], next: nil), for: SessionEventsRequest.newest)
        XCTAssertTrue(store.events.isEmpty)
    }

    func testFirstReaderPollCannotRevertARowFirstSeenLive() {
        var store = store([event("base", at: 10)], next: nil)
        let live = event("X", at: 20, content: "v2")
        store.applyLive(.init(events: [live]))
        store.apply(page([event("X", at: 20, content: "v1")], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.events.last?.content, "v2", "the differing first poll has not confirmed the live revision")
        store.apply(page([live], next: nil), for: SessionEventsRequest.newest)
        store.apply(page([event("X", at: 20, content: "v3")], next: nil), for: SessionEventsRequest.newest)
        XCTAssertEqual(store.events.last?.content, "v3", "matching Reader confirmation releases first-seen protection")
    }

    func testUnconfirmedLiveRowsSurviveSnapshotAndReleaseAfterReaderConfirmation() throws {
        var store = store([event("base", at: 10)], next: "older")
        let live = event("X", at: 20, content: "v2")
        store.applyLive(.init(events: [live]))
        let encoded = try JSONEncoder().encode(store.snapshot)
        var restored = SessionEventStore(snapshot: try JSONDecoder().decode(SessionEventSnapshot.self, from: encoded))
        restored.apply(page([event("X", at: 20, content: "v1")], next: "older"), for: SessionEventsRequest.newest)
        XCTAssertEqual(restored.events.last?.content, "v2")
        restored.apply(page([live], next: "older"), for: SessionEventsRequest.newest)
        XCTAssertFalse(restored.snapshot.mutations?.contains { $0.key == live.key } == true)
        restored.apply(page([event("X", at: 20, content: "v3")], next: "older"), for: SessionEventsRequest.newest)
        XCTAssertEqual(restored.events.last?.content, "v3")
    }

    func testReplayMarkersShrinkWithTranscriptAndNeverRetainPayloads() throws {
        var store = store([event("0", at: 0)], next: "older")
        for batch in 0..<11 {
            let rows = (1...100).map { offset in
                event("stream-\(batch * 100 + offset)", at: Double(batch * 100 + offset), content: String(repeating: "x", count: 16_000))
            }
            store.applyLive(.init(events: rows))
            XCTAssertLessThanOrEqual(store.retainedMutationCount, SessionEventStore.liveLimit)
            XCTAssertLessThanOrEqual(store.retainedMutationBytes, SessionEventMutation.maximumBytes)
        }
        XCTAssertEqual(store.events.count, SessionEventStore.liveLimit)
        XCTAssertTrue(store.snapshot.mutations?.allSatisfy { !$0.isEdit && $0.event == nil && !$0.removed } == true,
                      "first-seen markers stay compact until Reader confirms them")
        XCTAssertLessThan(try JSONEncoder().encode(store.snapshot.keepingNewest(0)).count, 1_000)
    }

    func testHeldEditsUseCompactMarkersAndOversizedTrimInvalidatesSnapshot() throws {
        let rows = (1...300).map { event("\($0)", at: Double($0)) }
        var store = store(rows, next: nil)
        store.applyLive(.init(events: (1...300).map {
            event("\($0)", at: Double($0), content: String(repeating: "x", count: 16_000))
        }))
        XCTAssertFalse(store.needsResync)
        XCTAssertEqual(store.snapshot.mutations?.count, 300)
        XCTAssertTrue(store.snapshot.mutations?.allSatisfy { $0.event == nil && !$0.removed } == true)
        XCTAssertLessThan(store.retainedMutationBytes, SessionEventMutation.maximumBytes)
        let trimmed = store.snapshot.keepingNewest(0)
        XCTAssertEqual(trimmed.requiresResync, true)
        XCTAssertTrue(trimmed.mutationBudgetValid)
        XCTAssertLessThan(try JSONEncoder().encode(trimmed).count, SessionEventMutation.maximumBytes)
    }

    func testUnloadedMutationOverflowRequiresAFreshResyncBeforeMergingPages() {
        var store = store([event("held", at: 10_000)], next: "older")
        let oldSequence = store.liveSequence
        store.applyLive(.init(events: (1...300).map {
            event("pending-\($0)", at: Double($0), content: String(repeating: "x", count: 16_000))
        }))
        XCTAssertTrue(store.needsResync)
        XCTAssertFalse(store.acceptsLive)
        XCTAssertLessThanOrEqual(store.retainedMutationCount, SessionEventMutation.maximumCount)
        XCTAssertLessThanOrEqual(store.retainedMutationBytes, SessionEventMutation.maximumBytes)
        XCTAssertTrue(store.snapshot.mutationBudgetValid)
        XCTAssertEqual(store.snapshot.requiresResync, true)
        let stale = page([event("held", at: 10_000, content: "stale")], next: nil)
        XCTAssertFalse(store.apply(stale, for: SessionEventsRequest.newest))
        XCTAssertFalse(store.apply(stale, for: SessionEventsRequest.newest, liveSequence: oldSequence, resync: true),
                       "a request preceding the overflow cannot clear the recovery requirement")
        XCTAssertEqual(store.events.first?.content, "text held")
        store.apply(page([event("fresh", at: 20_000)], next: nil), for: SessionEventsRequest.newest,
                    liveSequence: store.liveSequence, resync: true)
        XCTAssertFalse(store.needsResync)
        XCTAssertTrue(store.acceptsLive)
        XCTAssertEqual(ids(store), ["fresh"])
    }

    func testBackendSurvivesSnapshotAndTrimming() throws {
        let original = store([event("1", at: 10), event("2", at: 20)], next: "reader-cursor")
        let data = try JSONEncoder().encode(original.snapshot.keepingNewest(1))
        let restored = SessionEventStore(snapshot: try JSONDecoder().decode(SessionEventSnapshot.self, from: data))
        XCTAssertEqual(restored.backend, .reader)
        XCTAssertNil(restored.olderCursor)
        let legacy = SessionEventStore(snapshot: .init(sessionID: "s1", events: [event("old", at: 10)], olderCursor: "old", reachedStart: false))
        XCTAssertFalse(legacy.acceptsLive)
    }

    // MARK: Retry-After on polls

    func testAPollHonorsRetryAfterOn429And503() {
        for status in [429, 503] {
            var store = store([event("1", at: 0)], next: nil)
            store.failed(status: status, code: "", retryAfter: 40, now: base)
            XCTAssertEqual(store.retryAt, base.addingTimeInterval(40))
            func delay(_ after: TimeInterval) -> TimeInterval? {
                SessionEventPolling.interval(newestEventAt: base, now: base.addingTimeInterval(after), failures: store.failures,
                                             retryAt: store.retryAt)
            }
            XCTAssertEqual(delay(0), 40, "\(status)")
            XCTAssertEqual(delay(39), 10, "the usual backoff once it is longer")
            store.apply(page([event("1", at: 0)], next: nil), for: SessionEventsRequest.newest)
            XCTAssertNil(store.retryAt)
        }
        var other = store([event("1", at: 0)], next: nil)
        other.failed(status: 500, code: "", retryAfter: 40, now: base)
        XCTAssertNil(other.retryAt)
        // An old session has no timer, but a pause still ends in a read.
        XCTAssertEqual(SessionEventPolling.interval(newestEventAt: base.addingTimeInterval(-30 * 86_400), now: base, failures: 0,
                                                    retryAt: base.addingTimeInterval(40)), 40)
        XCTAssertNil(SessionEventPolling.interval(newestEventAt: base, now: base, failures: 1, unavailable: true,
                                                  retryAt: base.addingTimeInterval(40)))
    }
}

/// Following a stream: renewal, fallback, backoff and resync.
@MainActor
final class SessionLiveFollowerTests: XCTestCase {
    /// Stands in for Cloud and the chat. Each open takes the next script
    /// step; after the last, the run is cancelled.
    @MainActor
    private final class Script {
        enum Step {
            case frames([SessionLiveFrame], fails: Bool = false)
            case refused(SessionLiveRefusal)
            case offline
        }
        var steps: [Step]
        var log: [String] = []
        var fresh = true
        var allowsLive = true
        var current = true
        var invalidateDuringBase = false
        var cancelOnWait = false
        var baseLands = true
        var accepts = true
        var clock = base
        var isConnected = false
        var task: Task<SessionLiveFollower.Outcome, Never>?

        init(_ steps: [Step]) { self.steps = steps }

        func hooks() -> SessionLiveFollower.Hooks {
            .init(open: { cursor in
                guard !self.steps.isEmpty else {
                    self.task?.cancel()
                    throw CancellationError()
                }
                self.log.append("open \(cursor ?? "-")")
                self.clock += 5
                switch self.steps.removeFirst() {
                case .refused(let refusal): throw refusal
                case .offline: throw URLError(.notConnectedToInternet)
                case .frames(let frames, let fails):
                    return SessionLiveStream(frames: AsyncThrowingStream { continuation in
                        frames.forEach { continuation.yield($0) }
                        continuation.finish(throwing: fails ? URLError(.networkConnectionLost) : nil)
                    })
                }
            }, baseIsFresh: { self.fresh }, baseAllowsLive: { self.allowsLive }, loadBase: { resync in
                self.log.append(resync ? "resync read" : "read")
                if self.invalidateDuringBase { self.current = false; return false }
                if self.baseLands { self.fresh = true }
                defer { self.baseLands = true }
                return self.baseLands
            }, baseRetryDelay: { 10 }, apply: { delta, opening in
                self.log.append("apply \(delta.events.map(\.key.eventID).joined(separator: ","))\(opening ? " opening" : "")")
                return self.accepts
            }, connected: { connected in
                if connected != self.isConnected { self.log.append(connected ? "live" : "polling") }
                self.isConnected = connected
            }, isCurrent: { self.current }, sleep: {
                self.log.append("wait \(Int($0))")
                if self.cancelOnWait { self.task?.cancel() } else { self.clock += $0 }
            }, now: { self.clock })
        }

        func run(_ kept: SessionLiveFollower? = nil) async -> SessionLiveFollower.Outcome {
            let follower = kept ?? SessionLiveFollower(sessionID: "s1")
            let task = Task { await follower.run(self.hooks()) }
            self.task = task
            return await task.value
        }
    }

    private let ready = SessionLiveFrame.ready(sessionID: "s1")
    private func events(_ id: String, _ cursor: String?) -> SessionLiveFrame { .events(.init(events: [event(id, at: 1)]), cursor: cursor) }

    func testARenewedStreamResumesAtOnceAndConfirmsReplayBeforePausingPolls() async {
        let script = Script([
            .frames([ready, events("1", nil), events("2", "c1"), events("3", "c2"), .end(reason: "renew", cursor: "c3")]),
            .frames([ready, events("4", "c4"), .end(reason: "renew", cursor: nil)]),
        ])
        let outcome = await script.run()
        XCTAssertEqual(outcome, .cancelled)
        XCTAssertEqual(script.log, ["open -", "apply 1 opening", "apply 2 opening", "live", "apply 3", "polling", "open c3", "apply 4", "live", "polling"])
    }

    func testADroppedStreamFallsBackToPollingAndResumesFromItsCursor() async {
        let script = Script([.frames([ready, events("1", "c1")], fails: true), .offline, .offline,
                             .frames([ready, events("2", "c2")]), .offline])
        _ = await script.run()
        XCTAssertEqual(script.log, ["open -", "apply 1 opening", "live", "polling", "wait 1", "open c1", "wait 2", "open c1", "wait 4",
                                    "open c1", "apply 2", "live", "polling", "wait 1", "open c2", "wait 2"])
    }

    func testABusyStreamWaitsItsRetryAfterWhileTheChatPolls() async {
        let script = Script([.refused(.init(status: 429, retryAfter: 20)), .refused(.init(status: 503, retryAfter: 7)), .frames([ready])])
        _ = await script.run()
        XCTAssertEqual(script.log.prefix(6), ["open -", "wait 20", "open -", "wait 7", "open -", "wait 4"])
    }

    func testAResyncReadsThePageAgainAndOpensWithoutTheCursor() async {
        let script = Script([.frames([ready, events("1", "c1"), .resync(reason: "x")]), .frames([ready, events("2", "c2")]),
                             .refused(.init(status: 409)), .frames([ready])])
        _ = await script.run()
        XCTAssertEqual(script.log.prefix(12), ["open -", "apply 1 opening", "live", "polling", "resync read", "open -", "apply 2 opening", "live",
                                               "polling", "wait 1", "open c2", "resync read"])
    }

    func testAFailedResyncReadIsOwedUntilItLands() async {
        let script = Script([.frames([ready, .resync(reason: "x")]), .frames([ready])])
        script.baseLands = false
        _ = await script.run()
        XCTAssertEqual(script.log.prefix(5), ["open -", "resync read", "wait 10", "resync read", "open -"])
    }

    func testAStreamThatOnlyResyncsBacksOffAndLetsTheChatPoll() async {
        let resync = Script.Step.frames([ready, .resync(reason: "live_busy")])
        let script = Script([resync, resync, resync])
        _ = await script.run()
        XCTAssertEqual(script.log.prefix(7), ["open -", "resync read", "open -", "wait 2", "resync read", "open -", "wait 4"])
    }

    func testAStaleBaseIsReadBeforeAStreamWithoutACursor() async {
        let script = Script([.frames([ready])])
        script.fresh = false
        _ = await script.run()
        XCTAssertEqual(script.log.prefix(2), ["read", "open -"])
        // With a cursor the stream continues where it was: nothing to read.
        let follower = SessionLiveFollower(sessionID: "s1")
        _ = await Script([.frames([ready, events("1", "c1")])]).run(follower)
        let later = Script([.frames([ready])])
        later.fresh = false
        _ = await later.run(follower)
        XCTAssertEqual(later.log.first, "open c1")
    }

    func testReadyRenewAndResyncWithoutEventsNeverStopPolling() async {
        for frames in [[ready, .end(reason: "renew", cursor: nil)], [ready, .resync(reason: "busy")], [ready]] {
            let script = Script([.frames(frames), .refused(.init(status: 501))])
            _ = await script.run()
            XCTAssertFalse(script.log.contains("live"), script.log.joined(separator: ","))
        }
    }

    func testPollingResumesWhileRenewalRequestIsStillOpening() async {
        let replacementStarted = expectation(description: "replacement request opening")
        var replacement: CheckedContinuation<SessionLiveStream, Error>?
        var opens = 0
        var connected = false
        let follower = SessionLiveFollower(sessionID: "s1")
        let hooks = SessionLiveFollower.Hooks(open: { _ in
            opens += 1
            if opens == 1 {
                return SessionLiveStream(frames: AsyncThrowingStream { continuation in
                    continuation.yield(.ready(sessionID: "s1"))
                    continuation.yield(.events(.init(), cursor: "complete"))
                    continuation.yield(.end(reason: "renew", cursor: "complete"))
                    continuation.finish()
                })
            }
            XCTAssertFalse(connected, "the open request itself must not pause polling")
            return try await withCheckedThrowingContinuation { continuation in
                replacement = continuation
                replacementStarted.fulfill()
            }
        }, baseIsFresh: { true }, baseAllowsLive: { true }, loadBase: { _ in true }, baseRetryDelay: { 1 },
            apply: { _, _ in true }, connected: { connected = $0 }, sleep: { _ in })
        let following = Task { await follower.run(hooks) }
        await fulfillment(of: [replacementStarted], timeout: 2)
        XCTAssertFalse(connected)
        replacement?.resume(throwing: CancellationError())
        _ = await following.value
    }

    func testRenewalWithoutCompletedReplayResumesPolling() async {
        let script = Script([.frames([ready, events("1", "c1"), .end(reason: "renew", cursor: nil)]),
                             .frames([ready, .end(reason: "renew", cursor: nil)]), .refused(.init(status: 501))])
        _ = await script.run()
        XCTAssertEqual(script.log.filter { $0 == "live" }.count, 1)
        XCTAssertFalse(script.isConnected, "a ready-only renewal cannot keep polling paused")
    }

    func testInvalidatedResyncEndsInsteadOfRetryingAnObsoleteRun() async {
        let script = Script([.frames([ready, events("1", "c1"), .resync(reason: "backend changed")])])
        script.invalidateDuringBase = true
        let outcome = await script.run()
        XCTAssertEqual(outcome, .cancelled)
        XCTAssertFalse(script.log.contains(where: { $0.hasPrefix("wait ") }))
        XCTAssertFalse(script.isConnected)
    }

    func testEmptyCompletedReplayCanStopPolling() async {
        let script = Script([.frames([ready, .events(.init(), cursor: "empty-complete"), .end(reason: "renew", cursor: nil)])])
        _ = await script.run()
        XCTAssertTrue(script.log.contains("live"))
    }

    func testReopeningHonorsRetryAfterAndDisconnectedBackoff() async {
        for step in [Script.Step.refused(.init(status: 429, retryAfter: 90)), .refused(.init(status: 503, retryAfter: 70)), .offline] {
            let follower = SessionLiveFollower(sessionID: "s1", source: "codex")
            let first = Script([step])
            first.cancelOnWait = true
            _ = await first.run(follower)
            let deadline = follower.retryAt
            XCTAssertNotNil(deadline)
            let reopened = Script([.refused(.init(status: 501))])
            reopened.clock = first.clock
            _ = await reopened.run(follower)
            XCTAssertTrue(reopened.log.first?.hasPrefix("wait ") == true)
            XCTAssertEqual(reopened.log.dropFirst().first, "open -")
            XCTAssertNil(follower.retryAt)
        }
    }

    func testHistoryBaseNeverOpensAReaderStream() async {
        let script = Script([.frames([ready, events("1", "c1")])])
        script.allowsLive = false
        let outcome = await script.run()
        XCTAssertEqual(outcome, .unsupported)
        XCTAssertTrue(script.log.isEmpty)
    }

    func testFollowingEndsWhereThereIsNoStream() async {
        for step in [Script.Step.refused(.init(status: 501)), .frames([.ready(sessionID: "another")])] {
            let script = Script([step, .frames([ready])])
            let outcome = await script.run()
            XCTAssertEqual(outcome, .unsupported)
            XCTAssertEqual(script.steps.count, 1, "not opened again")
            XCTAssertFalse(script.isConnected)
        }
        let foreign = Script([.frames([ready, events("1", "c1")]), .frames([ready])])
        foreign.accepts = false
        let outcome = await foreign.run()
        XCTAssertEqual(outcome, .unsupported)
    }
}
