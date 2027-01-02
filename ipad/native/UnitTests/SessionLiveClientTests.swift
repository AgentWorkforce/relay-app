import XCTest
@testable import AgentRelayiPad

/// The live stream through the client, with stand-ins for Cloud's routes.
@MainActor
final class SessionLiveClientTests: XCTestCase {
    private let agent = RelayAgent(relay: ["name": "builder", "status": "active",
                                           "metadata": ["session_id": "s1", "source": "relay-desktop"]])

    private func event(_ id: String, at seconds: TimeInterval) -> SessionEvent {
        SessionEvent(key: .init(source: "codex", machineID: "m", kind: "assistant", eventID: id),
                     ts: Date(timeIntervalSince1970: 1_790_000_000 + seconds), kind: "assistant",
                     actorRole: "assistant", content: "synthetic \(id)")
    }

    private func page(_ ids: [Int], next: String? = "c") -> SessionEventPage {
        SessionEventPage(sessionID: "s1", events: ids.map { event("e\($0)", at: TimeInterval($0)) }, nextCursor: next, backend: .reader)
    }

    /// Streams the test feeds, one per open.
    @MainActor
    private final class Streams {
        var opened: [(source: String, cursor: String?)] = []
        var live: [AsyncThrowingStream<SessionLiveFrame, Error>.Continuation] = []
        var refusal: SessionLiveRefusal?

        func open(_ source: String, _ cursor: String?) throws -> SessionLiveStream {
            opened.append((source, cursor))
            if let refusal { throw refusal }
            let (stream, continuation) = AsyncThrowingStream<SessionLiveFrame, Error>.makeStream()
            live.append(continuation)
            return SessionLiveStream(frames: stream)
        }
    }

    private func until(_ what: String, timeout: TimeInterval = 5, file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) async {
        for _ in 0..<Int(timeout * 100) {
            if done() { return }
            try? await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("timed out: \(what)", file: file, line: line)
    }

    private func ids(_ client: RelayClient) -> [String] { client.sessionEvents["s1"]?.events.map(\.key.eventID) ?? [] }

    func testStreamedEventsAppearWithoutAPollAndPollsResumeWhenItDrops() async {
        let streams = Streams()
        let spy = SpySessionEventSnapshots()
        var reads = 0
        let client = RelayClient(sessionEventSnapshots: spy, sessionEventFetch: { _, _ in
            reads += 1
            return self.page([1, 2])
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(client.sessionLiveSource(for: agent), "codex", "the source the events name")
        XCTAssertFalse(client.sessionIsLive(for: agent))

        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("the stream opens") { streams.live.count == 1 }
        XCTAssertEqual(streams.opened.first?.source, "codex")
        XCTAssertNil(streams.opened.first?.cursor)
        streams.live[0].yield(.ready(sessionID: "s1"))
        try? await Task.sleep(for: .milliseconds(20))
        XCTAssertFalse(client.sessionIsLive(for: agent), "ready has delivered no replay")
        streams.live[0].yield(.events(.init(events: [event("e3", at: 3), event("e2", at: 2)]), cursor: "c1"))
        await until("live") { client.sessionIsLive(for: self.agent) }
        await until("the event shows") { self.ids(client) == ["e1", "e2", "e3"] }
        XCTAssertEqual(reads, 1, "no poll brought it")

        streams.live[0].finish(throwing: URLError(.networkConnectionLost))
        await until("polling again") { !client.sessionIsLive(for: self.agent) }
        await until("reopened from the cursor") { streams.opened.count == 2 }
        XCTAssertEqual(streams.opened.last?.cursor, "c1")

        following.cancel()
        await following.value
        XCTAssertFalse(client.sessionIsLive(for: agent))
        XCTAssertEqual(spy.saved.last?.events.count, 3, "what streamed is on disk once the chat closes")
    }

    func testAServerWithoutAStreamLeavesPollingAloneAndIsNotAskedAgain() async {
        let streams = Streams()
        streams.refusal = .init(status: 501)
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in self.page([1]) },
                                 sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        await client.followSessionLive(for: agent)
        await client.followSessionLive(for: agent)
        XCTAssertEqual(streams.opened.count, 1)
        XCTAssertFalse(client.sessionIsLive(for: agent))
        XCTAssertNotNil(client.sessionEventPollDelay(for: agent, chatActivityAt: Date()))
        XCTAssertEqual(ids(client), ["e1"])
    }

    func testARateLimitedReadWaitsItsRetryAfter() async {
        var reads = 0
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            reads += 1
            throw RelayAPIError(message: "slow down", status: 429, retryAfterSeconds: 90)
        })
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(reads, 1)
        await client.refreshSessionEvents(for: agent)
        await client.loadOlderSessionEvents(for: agent)
        XCTAssertEqual(reads, 1, "no read before the server's time")
        XCTAssertGreaterThan(client.sessionEventReadWait(for: agent), 80)
        XCTAssertGreaterThan(client.sessionEventPollDelay(for: agent, chatActivityAt: Date()) ?? 0, 80)
        XCTAssertEqual(client.sessionEventReadWait(for: agent, now: Date().addingTimeInterval(91)), 0)
    }

    func testAWorkspaceSwitchStopsTheStream() async {
        let streams = Streams()
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in self.page([1]) },
                                 sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("the stream opens") { streams.live.count == 1 }
        streams.live[0].yield(.ready(sessionID: "s1"))
        streams.live[0].yield(.events(.init(), cursor: "complete"))
        await until("live") { client.sessionIsLive(for: self.agent) }
        client.advanceSessionGeneration()
        XCTAssertFalse(client.sessionIsLive(for: agent))
        streams.live[0].yield(.events(.init(events: [event("e9", at: 9)]), cursor: "c1"))
        streams.live[0].finish()
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertNil(client.sessionEvents["s1"], "nothing of the old account comes back")
        following.cancel()
        await following.value
    }

    func testChangingSourcesNeverReusesThePreviousLiveCursor() async throws {
        let streams = Streams()
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in self.page([1]) },
                                 sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let first = Task { await client.followSessionLive(for: self.agent) }
        await until("first stream") { streams.live.count == 1 }
        streams.live[0].yield(.events(.init(events: [event("e2", at: 2)]), cursor: "codex-only"))
        await until("first replay") { client.sessionIsLive(for: self.agent) }
        first.cancel()
        await first.value
        client.noteSummarySearchResult(try XCTUnwrap(SummarySearchResult([
            "sessionId": "s1", "source": "claude", "sessionURL": "https://example.test/s1"
        ])))
        let second = Task { await client.followSessionLive(for: self.agent) }
        await until("new source") { streams.opened.count == 2 }
        XCTAssertEqual(streams.opened[1].source, "claude")
        XCTAssertNil(streams.opened[1].cursor)
        second.cancel()
        await second.value
    }

    func testFallbackDuringPollingOrOlderPagingStopsLiveAndReplacesRows() async {
        for older in [false, true] {
            let streams = Streams()
            var fallback = false
            let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
                if fallback {
                    return SessionEventPage(sessionID: "s1", events: [self.event("history-e1", at: 1)], nextCursor: "history-cursor")
                }
                return self.page([1, 2])
            }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
            await client.refreshSessionEvents(for: agent)
            let following = Task { await client.followSessionLive(for: self.agent) }
            await until("stream opens") { streams.live.count == 1 }
            streams.live[0].yield(.events(.init(events: [event("e3", at: 3)]), cursor: "reader-cursor"))
            await until("replay applied") { client.sessionIsLive(for: self.agent) }
            fallback = true
            if older { await client.loadOlderSessionEvents(for: agent) } else { await client.refreshSessionEvents(for: agent) }
            XCTAssertEqual(ids(client), ["history-e1"])
            XCTAssertFalse(client.sessionIsLive(for: agent))
            streams.live[0].yield(.events(.init(events: [event("e4", at: 4)]), cursor: "old-run"))
            try? await Task.sleep(for: .milliseconds(20))
            XCTAssertEqual(ids(client), ["history-e1"])
            following.cancel()
            await following.value
        }
    }

    func testMissingHeaderNeverOpensLiveEvenWithoutOverlappingContent() async {
        let streams = Streams()
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            SessionEventPage(sessionID: "s1", events: [], nextCursor: nil)
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        client.noteSummarySearchResult(SummarySearchResult([
            "sessionId": "s1", "source": "codex", "sessionURL": "https://example.test/s1"
        ])!)
        await client.refreshSessionEvents(for: agent)
        await client.followSessionLive(for: agent)
        XCTAssertTrue(streams.opened.isEmpty)
        XCTAssertFalse(client.sessionIsLive(for: agent))
    }

    func testRemovalOfAnUnloadedRowSurvivesUntilItsOlderPageArrives() async {
        let streams = Streams()
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, spec in
            spec.cursor == nil ? self.page([5, 6]) : self.page([1, 2], next: nil)
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("stream opens") { streams.live.count == 1 }
        streams.live[0].yield(.events(.init(removed: [event("e1", at: 1).key]), cursor: "removed"))
        await until("removal recorded") { client.sessionIsLive(for: self.agent) }
        await client.loadOlderSessionEvents(for: agent)
        XCTAssertEqual(ids(client), ["e2", "e5", "e6"])
        following.cancel()
        await following.value
    }

    func testFirstClientPollAfterDiskRestoreKeepsLiveMutations() async {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("LiveRestore-\(UUID().uuidString)")
        let cache = SessionEventDiskCache(directory: directory)
        defer {
            cache.flush()
            try? FileManager.default.removeItem(at: directory)
        }
        let client = RelayClient(sessionEventSnapshots: cache, sessionEventFetch: { _, _ in self.page([1, 2]) })
        client.cloudWorkspaceID = "9f1c2d3e-4b5a-4c6d-8e7f-901234567890"
        var original = SessionEventStore(sessionID: "s1")
        original.apply(page([1, 2]), for: SessionEventsRequest.newest)
        let prior = event("e2", at: 2)
        let edit = SessionEvent(key: prior.key, ts: prior.ts, kind: "assistant", actorRole: "assistant", content: "disk edit")
        original.applyLive(.init(events: [edit], removed: [event("e1", at: 1).key]))
        cache.save(original.snapshot, workspaceID: client.cloudWorkspaceID!)
        cache.flush()
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(ids(client), ["e2"])
        XCTAssertEqual(client.sessionEvents["s1"]?.events.first?.content, "disk edit")
    }

    func testBackendTransitionsKeepTheLiveRetryDeadline() async {
        let streams = Streams()
        streams.refusal = .init(status: 429, retryAfter: 90)
        var backend = SessionEventsBackend.reader
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            var page = self.page([1])
            page.backend = backend
            return page
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let first = Task { await client.followSessionLive(for: self.agent) }
        await until("the retry deadline is recorded") { client.sessionLiveRetryWait(for: self.agent) > 80 }
        backend = .history
        await client.refreshSessionEvents(for: agent)
        XCTAssertGreaterThan(client.sessionLiveRetryWait(for: agent), 80)
        backend = .reader
        await client.refreshSessionEvents(for: agent)
        XCTAssertGreaterThan(client.sessionLiveRetryWait(for: agent), 80)
        let reopened = Task { await client.followSessionLive(for: self.agent) }
        try? await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(streams.opened.count, 1, "backend invalidation cannot bypass Retry-After")
        first.cancel()
        reopened.cancel()
        await first.value
        await reopened.value
    }

    func testHistoryToReaderRestartsTheLiveTaskOnTheSameHarness() async {
        let streams = Streams()
        var backend = SessionEventsBackend.history
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            var page = self.page([1])
            page.backend = backend
            return page
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let source = client.sessionLiveSource(for: agent)
        let historyRevision = client.sessionLiveTaskRevision(for: agent)
        await client.followSessionLive(for: agent)
        XCTAssertTrue(streams.opened.isEmpty)
        backend = .reader
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(client.sessionLiveSource(for: agent), source)
        XCTAssertNotEqual(client.sessionLiveTaskRevision(for: agent), historyRevision,
                          "the view task restarts even when the harness stays unchanged")
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("Reader stream opens") { streams.live.count == 1 }
        XCTAssertNil(streams.opened.first?.cursor)
        streams.live[0].yield(.events(.init(), cursor: "complete"))
        await until("Reader replay is live") { client.sessionIsLive(for: self.agent) }
        following.cancel()
        await following.value
    }

    func testUnchangedOpeningReplayDoesNotBlockNewerPollWhenLiveIsUnavailable() async {
        let streams = Streams()
        let original = event("e1", at: 1)
        var row = original
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            SessionEventPage(sessionID: "s1", events: [row], nextCursor: nil, backend: .reader)
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("opening replay") { streams.live.count == 1 }
        streams.live[0].yield(.events(.init(events: [original]), cursor: "complete"))
        await until("live replay completed") { client.sessionIsLive(for: self.agent) }
        streams.refusal = .init(status: 501)
        streams.live[0].finish()
        await following.value
        row = SessionEvent(key: original.key, ts: original.ts, kind: "assistant", content: "newer fallback poll")
        await client.refreshSessionEvents(for: agent)
        XCTAssertFalse(client.sessionIsLive(for: agent))
        XCTAssertEqual(client.sessionEvents["s1"]?.events.first?.content, "newer fallback poll")
    }

    func testOpeningOverflowAutomaticallyRecoversInADormantChatWithoutManualRefresh() async {
        let streams = Streams()
        let spy = SpySessionEventSnapshots()
        var reads = 0
        let client = RelayClient(sessionEventSnapshots: spy, sessionEventFetch: { _, _ in
            reads += 1
            return self.page(reads == 1 ? [10_000] : [20_000])
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let dormant = event("e10000", at: 10_000).ts!.addingTimeInterval(8 * 86_400)
        XCTAssertNil(client.sessionEventPollDelay(for: agent, now: dormant), "this chat has no poll timer")
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("first stream") { streams.live.count == 1 }
        XCTAssertFalse(client.sessionIsLive(for: agent), "the opening replay has not completed")
        let pending = (1...300).map { index -> SessionEvent in
            let row = event("pending-\(index)", at: Double(index))
            return SessionEvent(key: row.key, ts: row.ts, kind: "assistant", content: String(repeating: "x", count: 16_000))
        }
        // No cursor: overflow occurs before the chat ever becomes live. No
        // manual refresh or view poll task drives the recovery below.
        streams.live[0].yield(.events(.init(events: pending), cursor: nil))
        await until("automatic base reload", timeout: 8) {
            reads >= 2 && client.sessionEvents["s1"]?.needsResync == false
        }
        await until("automatic replacement stream") { streams.live.count >= 2 }
        XCTAssertEqual(ids(client), ["e20000"])
        XCTAssertEqual(reads, 2)
        XCTAssertTrue(spy.removed.contains("s1"), "overflow immediately invalidates the unsafe prior cache")
        XCTAssertNil(streams.opened.last?.cursor)
        guard streams.live.count >= 2 else {
            following.cancel()
            await following.value
            return
        }
        streams.live[1].yield(.events(.init(), cursor: "complete"))
        await until("automatically live again") { client.sessionIsLive(for: self.agent) }
        following.cancel()
        await following.value
    }

    func testDifferingFallbackPollDoesNotReplaceFirstSeenLiveRevision() async {
        let streams = Streams()
        let base = event("base", at: 1)
        let x = event("X", at: 2)
        func revision(_ text: String) -> SessionEvent {
            SessionEvent(key: x.key, ts: x.ts, kind: "assistant", actorRole: "assistant", content: text)
        }
        var rows = [base]
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            SessionEventPage(sessionID: "s1", events: rows, nextCursor: nil, backend: .reader)
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("opening stream") { streams.live.count == 1 }
        streams.live[0].yield(.events(.init(events: [revision("v2")]), cursor: "complete"))
        await until("live v2") { client.sessionIsLive(for: self.agent) }
        streams.refusal = .init(status: 501)
        streams.live[0].finish()
        await following.value
        rows = [base, revision("v1")]
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(client.sessionEvents["s1"]?.events.last?.content, "v2")
        rows = [base, revision("v2")]
        await client.refreshSessionEvents(for: agent)
        rows = [base, revision("v3")]
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(client.sessionEvents["s1"]?.events.last?.content, "v3")
    }

    func testOrdinaryPollDuringServerResyncWaitCannotSatisfyReconciliation() async {
        let streams = Streams()
        let first = event("e1", at: 1)
        let second = event("e2", at: 2)
        let removed = event("e3", at: 3)
        func revision(_ content: String) -> SessionEvent {
            SessionEvent(key: first.key, ts: first.ts, kind: "assistant", actorRole: "assistant", content: content)
        }
        var reads = 0
        let client = RelayClient(sessionEventSnapshots: SpySessionEventSnapshots(), sessionEventFetch: { _, _ in
            reads += 1
            return SessionEventPage(sessionID: "s1", events: reads == 1 ? [first, second] : [revision("Reader v3"), second],
                                    nextCursor: nil, backend: .reader)
        }, sessionLiveOpen: { _, source, cursor in try streams.open(source, cursor) })
        await client.refreshSessionEvents(for: agent)
        let following = Task { await client.followSessionLive(for: self.agent) }
        await until("first stream") { streams.live.count == 1 }
        streams.live[0].yield(.events(.init(events: [revision("live v2"), removed]), cursor: "complete"))
        await until("live replay") { client.sessionIsLive(for: self.agent) }
        streams.live[0].yield(.resync(reason: "missed changes"))
        await until("server resync starts waiting") { !client.sessionIsLive(for: self.agent) }
        try? await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(reads, 1, "the follower is waiting for read spacing")
        // This ordinary poll lands after the resync began. It deliberately
        // cannot remove e3 or replace the protected live revision of e1.
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(reads, 2)
        XCTAssertEqual(ids(client), ["e1", "e2", "e3"])
        XCTAssertEqual(client.sessionEvents["s1"]?.events.first?.content, "live v2")
        await until("authoritative resync reopens the stream", timeout: 8) { streams.live.count >= 2 }
        XCTAssertEqual(reads, 3, "the ordinary poll must not discharge the server resync")
        XCTAssertEqual(ids(client), ["e1", "e2"])
        XCTAssertEqual(client.sessionEvents["s1"]?.events.first?.content, "Reader v3")
        XCTAssertNil(streams.opened.last?.cursor)
        following.cancel()
        await following.value
    }

    // MARK: Transport

    func testTheTransportReadsFramesAndRefusals() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [LiveURLProtocol.self]
        let session = URLSession(configuration: configuration)
        let request = URLRequest(url: try XCTUnwrap(URL(string: "https://live.test/live")))

        LiveURLProtocol.answer = (200, ["Content-Type": "text/event-stream; charset=utf-8"],
                                  "event: ready\ndata: {\"sessionId\":\"s1\"}\n\n: keep-alive\n\nevent: end\ndata: {\"reason\":\"renew\"}\n\n")
        var frames: [SessionLiveFrame] = []
        for try await frame in try await SessionLiveStream.open(request, session: session).frames { frames.append(frame) }
        XCTAssertEqual(frames, [.ready(sessionID: "s1"), .end(reason: "renew", cursor: nil)])

        for (status, headers, expected) in [(429, ["Retry-After": "9"], SessionLiveRefusal(status: 429, retryAfter: 9)),
                                            (503, ["Retry-After": "5"], SessionLiveRefusal(status: 503, retryAfter: 5)),
                                            (501, [:], SessionLiveRefusal(status: 501)),
                                            (200, ["Content-Type": "text/html"], SessionLiveRefusal(status: 502))] {
            LiveURLProtocol.answer = (status, headers, "{}")
            do {
                _ = try await SessionLiveStream.open(request, session: session)
                XCTFail("opened on \(status)")
            } catch {
                XCTAssertEqual(error as? SessionLiveRefusal, expected)
            }
        }
    }
}

private final class LiveURLProtocol: URLProtocol {
    nonisolated(unsafe) static var answer: (status: Int, headers: [String: String], body: String) = (200, [:], "")

    override class func canInit(with request: URLRequest) -> Bool { request.url?.host == "live.test" }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let answer = Self.answer
        guard let url = request.url,
              let response = HTTPURLResponse(url: url, statusCode: answer.status, httpVersion: "HTTP/1.1", headerFields: answer.headers) else { return }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(answer.body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
