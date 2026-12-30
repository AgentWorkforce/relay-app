import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

final class ChatTimelineTests: XCTestCase {
    private func entry(_ id: String, role: String = "assistant", kind: String = "text", text: String? = nil,
                       at: Int64, image: String? = nil, truncated: Bool = false) -> LocalTranscriptEntry {
        LocalTranscriptEntry(id: id, imagePath: image, kind: kind, role: role, text: text ?? id,
                             timestampMs: at, truncated: truncated)
    }

    private func message(_ id: String, _ text: String, mine: Bool, second: Int? = nil) -> DirectMessage {
        DirectMessage(createdAt: second.map { String(format: "1970-01-01T00:00:%02dZ", $0) }, id: id, mine: mine,
                      sender: mine ? "ada" : "ops", text: text)
    }

    private func frame(_ id: String, _ body: String) -> String {
        "[via Agent Relay — from @ada (ada@mini) to @ops · message \(id) · ref 1a]\n\n\(body)\n[end of Agent Relay message · ref 1a]"
    }

    private func ids(_ timeline: ChatTimeline, _ messages: [DirectMessage] = []) -> [String] {
        timeline.items(with: messages).flatMap { item -> [String] in
            switch item {
            case .message(let message): return [message.id]
            case .session(let entries): return entries.map(\.id)
            }
        }
    }

    func testNewestPageKeepsWhatItMeetsAndDropsWhatItDoesNot() {
        var timeline = ChatTimeline()
        timeline.replace(CloudTranscriptPage(entries: [entry("c", at: 3), entry("b", at: 2), entry("a", at: 1)], nextCursor: "older"))
        timeline.replace(CloudTranscriptPage(entries: [entry("d", at: 4), entry("c", at: 3)], nextCursor: "older"))
        XCTAssertEqual(ids(timeline), ["a", "b", "c", "d"])
        timeline.replace(CloudTranscriptPage(entries: [entry("z", at: 9), entry("y", at: 8)], nextCursor: "older"))
        XCTAssertEqual(ids(timeline), ["y", "z"], "A gap is not shown as if nothing were missing.")
        XCTAssertTrue(timeline.hasEarlier)
        timeline.replace(CloudTranscriptPage(entries: [entry("z", at: 9)]))
        XCTAssertEqual(ids(timeline), ["z"])
        XCTAssertFalse(timeline.hasEarlier)
        timeline.clear()
        XCTAssertEqual(ids(timeline), [])
    }

    func testDirectMessagesGoInByTimeAndPendingOnesLast() {
        var timeline = ChatTimeline()
        timeline.replace(CloudTranscriptPage(entries: [entry("b", at: 30_000), entry("a", at: 10_000)]))
        let messages = [message("1", "first", mine: true, second: 20), message("2", "second", mine: false),
                        PendingMessages.echo("third", id: "x"), message("3", "fourth", mine: false, second: 40)]
        XCTAssertEqual(ids(timeline, messages), ["a", "1", "2", "b", "3", "pending:x"])
    }

    func testMessageTheSessionAlsoShowsAppearsOnce() {
        var timeline = ChatTimeline()
        timeline.replace(CloudTranscriptPage(entries: [
            entry("cut", role: "user", text: frame("250563339907737000", "lo"), at: 40_000, truncated: true),
            entry("in", role: "user", text: frame("250563339907735552", "yes"), at: 20_000),
        ]))
        let messages = [message("250563339907735552", "yes", mine: true, second: 10),
                        message("250563339907735999", "yes", mine: true, second: 30),
                        message("250563339907737000", "long", mine: true, second: 39)]
        XCTAssertEqual(ids(timeline, messages),
                       ["in", "250563339907735999", "250563339907737000", "cut"])
    }

    func testCopyWithOtherWordsDoesNotHideTheMessage() {
        var timeline = ChatTimeline()
        timeline.replace(CloudTranscriptPage(entries: [
            entry("in", role: "user", text: frame("250563339907735552", "Delete it"), at: 20_000),
        ]))
        XCTAssertEqual(ids(timeline, [message("250563339907735552", "Ship it", mine: true, second: 10)]),
                       ["250563339907735552", "in"])
    }

    func testRepeatedCallIsOneAndAnImageElsewhereIsAPlaceholder() {
        var timeline = ChatTimeline()
        timeline.replace(CloudTranscriptPage(entries: [
            entry("pasted", role: "user", text: "Look [Image: source: /Users/bo/a b.png]\n[Image: source: /tmp/2.png] here", at: 4),
            entry("shot", role: "user", text: "", at: 3, image: "/etc/passwd"),
            entry("call", kind: "tool_use", text: "Bash ls", at: 2), entry("echo", text: "Bash ls", at: 1),
        ]))
        XCTAssertEqual(ids(timeline), ["call", "shot", "pasted"])
        XCTAssertNil(timeline.entries[1].imagePath)
        XCTAssertEqual(timeline.entries[1].text, ChatTimeline.imageElsewhere)
        XCTAssertEqual(timeline.entries[2].text, "Look \(ChatTimeline.imageElsewhere)\n\(ChatTimeline.imageElsewhere) here")
    }

    func testOnlyAnUploadedAgentElsewhereNamesASession() {
        func session(_ name: String, _ place: RosterWhere, _ id: String?) -> String? {
            ChatAgent.list(rows: [], roster: [
                RosterAgent(address: "\(name)@x", description: "", isSelf: true, kind: "agent", liveness: .live,
                            name: name, sessionId: id, status: "active", where: place),
            ], localAgents: [], summaries: [:], now: 0).first?.uploadedSessionID
        }
        XCTAssertEqual(session("ops", .otherDesktop, "s1"), "s1")
        XCTAssertNil(session("ops", .otherDesktop, nil))
        XCTAssertNil(session("ops", .otherDesktop, ""))
        XCTAssertNil(session("Skip", .cloud, "s1"), "The Skip lead's conversation is its replies.")
        XCTAssertEqual(session("skip", .otherDesktop, "s1"), "s1")
    }

    func testAgentIsHiddenOnlyByItsSessionOrItsExactAddressHere() {
        func elsewhere(_ local: LocalSession, isSelf: Bool = true) -> Int {
            ChatAgent.list(rows: LocalSessionRow.merge(uploads: [], sessions: [local]), roster: [
                RosterAgent(address: "other@cloud", description: "", isSelf: isSelf, kind: "agent", liveness: .live,
                            name: "other", sessionId: "s-9", status: "active", where: .cloud),
            ], localAgents: [], summaries: [:], now: 0).filter { !$0.isLocal }.count
        }
        func session(_ id: String, title: String = "Work", address: String? = nil) -> LocalSession {
            LocalSession(live: true, registration: address.map { SessionRegistration(addedBySession: false, address: $0, name: "other") },
                         suggestedName: "x", target: Target(id: id, kind: .codex), title: title)
        }
        XCTAssertEqual(elsewhere(session("a", title: "other")), 1)
        XCTAssertEqual(elsewhere(session("b", address: "other@desk")), 1, "The same name at another address is another agent.")
        XCTAssertEqual(elsewhere(session("s-9")), 0)
        XCTAssertEqual(elsewhere(session("s-9"), isSelf: false), 0)
        XCTAssertEqual(elsewhere(session("b", address: "other@cloud")), 0)
    }

    @MainActor func testAnswerFromAnEarlierConnectionIsDropped() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.cloud_transcript.follow") { params in
            if params["after"] is String { Thread.sleep(forTimeInterval: 1); return ["revision": "r", "live": true] }
            return ["revision": "r", "live": true, "page": ["entries": [
                ["id": "e", "role": "assistant", "kind": "text", "text": "e", "timestamp_ms": 1, "truncated": false]]]]
        }
        let session = ChatUploadedSession(client: CoreClient(socketPath: core.path))
        // The connection changes during the first read only.
        var asked = 0
        let task = Task { await session.follow(.init(sessionID: "s1", shown: true), connection: { asked += 1; return min(asked, 2) }) }
        defer { task.cancel() }
        let shown = await eventually { !session.timeline.entries.isEmpty }
        XCTAssertTrue(shown)
        let reads = core.calls.filter { $0.method == "sessions.cloud_transcript.follow" && !($0.params["after"] is String) }
        XCTAssertEqual(reads.count, 2, "The first answer is dropped and asked for again.")
    }

    @MainActor func testSessionIsFollowedAndARefusalClearsItWithTheReason() async {
        let core = FakeCore()
        defer { core.stop() }
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("sessions.cloud_transcript.follow") { params in
            func page(_ id: String) -> [String: Any] {
                ["entries": [["id": id, "role": "assistant", "kind": "text", "text": id, "timestamp_ms": 1, "truncated": false]]]
            }
            switch params["after"] as? String {
            case nil: return ["revision": "1", "live": true, "page": page("first")]
            case "1": return ["revision": "2", "live": true, "page": page("second")]
            default:
                release.wait()
                throw FakeCore.Failure(kind: "cloud_refused", message: "It is private now.")
            }
        }
        let session = ChatUploadedSession(client: CoreClient(socketPath: core.path))
        let task = Task { await session.follow(.init(sessionID: "s1", shown: true), connection: { 1 }) }
        defer { task.cancel() }
        let followed = await eventually { session.timeline.entries.map(\.id) == ["second"] }
        XCTAssertTrue(followed)
        XCTAssertNil(session.error)
        XCTAssertEqual(core.lastParams("sessions.cloud_transcript.follow")?["session_id"] as? String, "s1")
        release.signal()
        let refused = await eventually { session.error == ChatTimeline.failure("It is private now.") }
        XCTAssertTrue(refused)
        XCTAssertTrue(session.timeline.entries.isEmpty)
    }
}
