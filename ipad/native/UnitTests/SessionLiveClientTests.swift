import XCTest
@testable import AgentRelayiPad

/// The live stream through `RelayClient`: what the open chat shows and saves.
@MainActor
final class SessionLiveClientTests: XCTestCase {
    private let agent = RelayAgent(relay: ["name": "builder", "status": "active",
                                           "metadata": ["session_id": "s1", "source": "relay-desktop"]])

    private func event(_ id: String, _ second: Double) -> SessionEvent {
        SessionEvent(key: .init(source: "codex", machineID: "m", kind: "session_event", eventID: id),
                     ts: Date(timeIntervalSince1970: 1_790_000_000 + second), kind: "session_event", actorRole: "assistant", content: id)
    }

    func testTheChatShowsAndSavesWhatTheStreamBrings() async throws {
        let spy = SpySessionEventSnapshots()
        var opened: [String] = []
        var push: AsyncThrowingStream<SessionLiveFrame, Error>.Continuation?
        let client = RelayClient(sessionEventSnapshots: spy, sessionEventFetch: { _, _ in
            SessionEventPage(sessionID: "s1", events: [self.event("e1", 1)], nextCursor: nil)
        }, sessionLiveOpen: { id, source, cursor in
            opened.append("\(id) \(source) \(cursor ?? "-")")
            return SessionLiveFollower.Frames { push = $0 }
        })
        await client.refreshSessionEvents(for: agent)
        let before = try XCTUnwrap(client.sessionEventPollDelay(for: agent, chatActivityAt: Date()))
        let following = Task { await client.followSessionEvents(for: agent) }
        while push == nil { await Task.yield() }
        XCTAssertEqual(opened, ["s1 codex -"])
        push?.yield(.ready(complete: false))
        push?.yield(.events(.init(events: [event("e1", 1), event("e2", 2)]), cursor: "c1"))
        while client.sessionEvents["s1"]?.events.count != 2 { await Task.yield() }
        XCTAssertTrue(client.liveSessions.contains("s1"))
        XCTAssertLessThan(before, SessionEventPolling.liveInterval)
        XCTAssertEqual(client.sessionEventPollDelay(for: agent, chatActivityAt: Date()), SessionEventPolling.liveInterval)
        XCTAssertEqual(spy.saved.last?.events.count, 2)

        // Closing the chat ends the stream; the next one resumes where it was.
        following.cancel()
        await following.value
        XCTAssertFalse(client.liveSessions.contains("s1"))
        push = nil
        let again = Task { await client.followSessionEvents(for: agent) }
        while push == nil { await Task.yield() }
        XCTAssertEqual(opened.last, "s1 codex c1")

        // Nothing of one identity reaches the next.
        client.advanceSessionGeneration()
        push?.yield(.events(.init(events: [event("e3", 3)]), cursor: "c2"))
        push?.finish()
        again.cancel()
        await again.value
        XCTAssertNil(client.sessionEvents["s1"])
        XCTAssertTrue(client.liveSessions.isEmpty)
    }
}
