import XCTest
@testable import AgentRelayiPad

@MainActor
final class AgentRelayLogTests: XCTestCase {
    private func agent() -> RelayAgent {
        RelayAgent(relay: ["id": "agent-builder", "name": "builder", "address": "builder@remote.example.test", "status": "active",
            "metadata": ["session_id": "native-session", "cli": "codex", "activity": ["doing": "Checking the receipts", "updated_ms": 1_800_000_000_000]]])
    }
    private var threads: [JSONObject] {
        [["id": "thread-builder", "participants": ["builder", "scout"]],
         ["id": "thread-other", "participants": ["someone", "other"]]]
    }
    private func message(_ id: Int, sender: String = "scout", text: String? = nil) -> JSONObject {
        ["id": String(id), "agent_name": sender, "text": text ?? "Message \(id)", "created_at": "2026-12-15T00:00:00Z"]
    }

    func testReadsOnlyTargetConversationsAndFiltersChannelIdentity() async throws {
        var calls: [String] = []
        let log = try await AgentRelayLogReader.read(agent: agent(), previous: .init(), older: false) { path in
            calls.append(path)
            if path == "/dm/conversations/all" { return self.threads }
            if path.hasPrefix("/dm/conversations/thread-builder/") {
                return [self.message(2, sender: "builder"), self.message(1), self.message(3, sender: "outsider")]
            }
            return [["id": "log-a", "message_id": "4", "agent_id": "agent-builder", "channel_name": "launch",
                     "delivery_kind": "channel", "text": "Posted the result"],
                    ["id": "log-b", "message_id": "5", "agent_id": "wrong-agent", "channel_name": "launch",
                     "delivery_kind": "channel", "text": "Not this agent"]] as [JSONObject]
        }
        XCTAssertEqual(Set(log.messages.keys), ["1", "2", "4"])
        XCTAssertEqual(log.messages["1"]?.incoming, true)
        XCTAssertEqual(log.messages["2"]?.counterpart, "scout")
        XCTAssertEqual(log.messages["4"]?.counterpart, "#launch")
        XCTAssertFalse(calls.contains { $0.contains("thread-other/") })
        XCTAssertEqual(calls.count, 3)
    }

    func testOlderPagesRemainAfterLiveRefreshAndLiveGapsAreDrained() async throws {
        var newest = 100
        var calls: [String] = []
        func fetch(_ path: String) -> Any {
            calls.append(path)
            if path == "/dm/conversations/all" { return threads }
            if path.hasPrefix("/console/") { return [JSONObject]() }
            let before = URLComponents(string: "https://example.test" + path)?.queryItems?.first { $0.name == "before" }?.value.flatMap(Int.init)
            let end = min(newest, (before ?? (newest + 1)) - 1)
            guard end > 0 else { return [JSONObject]() }
            return stride(from: end, through: max(1, end - 99), by: -1).map { message($0) }
        }
        var log = try await AgentRelayLogReader.read(agent: agent(), previous: .init(), older: false, fetch: fetch)
        XCTAssertEqual(log.messages.count, 100)
        XCTAssertTrue(log.hasOlder)
        log = try await AgentRelayLogReader.read(agent: agent(), previous: log, older: true, fetch: fetch)
        XCTAssertFalse(log.hasOlder)
        newest = 250
        log = try await AgentRelayLogReader.read(agent: agent(), previous: log, older: false, fetch: fetch)
        XCTAssertEqual(log.messages.count, 250)
        XCTAssertEqual(log.threads["thread-builder"]?.newest, "250")
        XCTAssertTrue(calls.contains { $0.contains("before=151") })
        XCTAssertNotNil(log.messages["1"])
    }

    func testUnsupportedChannelLogKeepsDMsAndDoesNotRetryThatRoute() async throws {
        var channelReads = 0
        func fetch(_ path: String) throws -> Any {
            if path == "/dm/conversations/all" { return threads }
            if path.hasPrefix("/console/") {
                channelReads += 1
                throw RelayAPIError(message: "Unavailable", status: 501)
            }
            return [message(1)]
        }
        let first = try await AgentRelayLogReader.read(agent: agent(), previous: .init(), older: false, fetch: fetch)
        let second = try await AgentRelayLogReader.read(agent: agent(), previous: first, older: false, fetch: fetch)
        XCTAssertTrue(second.channelsUnavailable)
        XCTAssertNotNil(second.messages["1"])
        XCTAssertEqual(channelReads, 1)
    }

    func testRepeatedCursorAndMalformedPagesAreRefused() async throws {
        var previous = AgentRelayLog()
        previous.threads["thread-builder"] = .init(id: "thread-builder", participants: ["builder", "scout"], newest: "older")
        do {
            _ = try await AgentRelayLogReader.read(agent: agent(), previous: previous, older: false) { path in
                if path == "/dm/conversations/all" { return self.threads }
                return (1...100).reversed().map { self.message($0) }
            }
            XCTFail("Repeated cursor must not claim a synchronized gap")
        } catch is RelayAPIError {}
        do {
            _ = try await AgentRelayLogReader.read(agent: agent(), previous: .init(), older: false) { _ in JSONObject() }
            XCTFail("An unknown response must not look like empty history")
        } catch is RelayAPIError {}
    }

    func testUnavailableSourceRecoversAfterBackoff() async throws {
        let now = Date()
        var previous = AgentRelayLog()
        previous.unavailable = true
        previous.channelsUnavailable = true
        previous.channelRetryAt = now.addingTimeInterval(60)
        var channels = 0
        func fetch(_ path: String) -> Any {
            if path == "/dm/conversations/all" { return [JSONObject]() }
            channels += 1
            return [JSONObject]()
        }
        let early = try await AgentRelayLogReader.read(agent: agent(), previous: previous, older: false, now: now, fetch: fetch)
        XCTAssertEqual(channels, 0)
        XCTAssertFalse(early.unavailable)
        let recovered = try await AgentRelayLogReader.read(agent: agent(), previous: early, older: false,
                                                          now: now.addingTimeInterval(61), fetch: fetch)
        XCTAssertEqual(channels, 1)
        XCTAssertFalse(recovered.channelsUnavailable)
    }

    func testPathsEncodeIdentifiersAndNeverAcceptDotSegments() {
        XCTAssertEqual(AgentRelayLogReader.threadPath("a/b?x=y", before: "1&x=2"),
                       "/dm/conversations/a%2Fb%3Fx%3Dy/messages?limit=100&before=1%26x%3D2")
        XCTAssertNil(AgentRelayLogReader.threadPath(".."))
        XCTAssertNil(AgentRelayLogReader.channelPath(""))
    }

    func testPublishedActivityIsDeduplicatedAndKeepsItsActualTimestamp() {
        var log = AgentRelayLog()
        log.observe(agent())
        log.observe(agent())
        XCTAssertEqual(log.activity.count, 1)
        XCTAssertEqual(log.activity[0].content, "Checking the receipts")
        XCTAssertEqual(log.activity[0].ts, Date(timeIntervalSince1970: 1_800_000_000))
    }

    func testGroupMessageDoesNotInventARecipientHandle() async throws {
        let log = try await AgentRelayLogReader.read(agent: agent(), previous: .init(), older: false) { path in
            if path == "/dm/conversations/all" {
                return [["id": "group", "participants": ["builder", "scout", "helper"]]] as [JSONObject]
            }
            if path.hasPrefix("/console/") { return [JSONObject]() }
            return [self.message(1, sender: "builder")]
        }
        XCTAssertEqual(log.messages["1"]?.counterpart, "")
        XCTAssertEqual(log.rows.first?.mark?.label, "⇄ Agent Relay · sent")
    }

    func testRelayTimelineDeduplicatesPersonDMAndNativeEnvelope() {
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        let shared = AgentRelayLog.Message(id: "m1", sender: "scout", counterpart: "scout", incoming: true,
                                          text: "Review ready", date: date)
        let prompt = SessionEvent(key: .init(source: "codex", machineID: "machine", kind: "prompt", eventID: "e1"),
            ts: date, kind: "prompt", actorRole: "user", content:
            "[via Agent Relay — from @scout to @builder · message m1 · ref abcdef123456]\n[reply: x]\n\nReview ready\n[end of Agent Relay message · ref abcdef123456]")
        let items = SessionTimeline.items(messages: [], events: [prompt], me: "me", relayLog: [shared])
        XCTAssertEqual(items.count, 1)
        let dm = RelayMessage(["id": "m1", "agent_name": "scout", "text": "Review ready"], index: 0)
        XCTAssertEqual(SessionTimeline.items(messages: [dm], events: [], relayLog: [shared]).count, 1)
        let another = AgentRelayLog.Message(id: "m2", sender: "other", counterpart: "other", incoming: true,
                                           text: "Review ready", date: date)
        XCTAssertEqual(SessionTimeline.items(messages: [], events: [], relayLog: [shared, another]).count, 2)
    }

    func testClientSyncDoesNotRequireCloudHistoryAndWorkspaceChangeClearsIt() async throws {
        let client = RelayClient()
        guard client.usesAgentSessionLog(for: agent()) else { throw XCTSkip("Alpha-only log") }
        client.paired = true
        client.summaryCredentialReady = false
        client.cloudWorkspaceID = "log-workspace"
        client.selectConversation(agent())
        client.agentRelayLogFetch = { path in
            if path == "/dm/conversations/all" { return self.threads }
            if path.hasPrefix("/console/") { return [JSONObject]() }
            return [self.message(1)]
        }
        await client.refreshAgentRelayLog(for: agent())
        XCTAssertFalse(client.canLoadSummaries)
        XCTAssertNotNil(client.agentRelayLog(for: agent())?.messages["1"])
        client.cloudWorkspaceID = "other-workspace"
        XCTAssertTrue(client.agentRelayLogs.isEmpty)
    }

    func testSessionLogMessagesGetReceiptsForTheirOneRecipientOnly() async throws {
        let client = RelayClient()
        guard client.usesAgentSessionLog(for: agent()) else { throw XCTSkip("Alpha-only log") }
        client.paired = true
        client.selectConversation(agent())
        let name = agent().name, at = "2026-10-08T12:55:15Z"
        let message = { (id: String, counterpart: String, incoming: Bool) in
            AgentRelayLog.Message(id: id, sender: incoming ? counterpart : name, counterpart: counterpart,
                                  incoming: incoming, text: "Invented", date: nil)
        }
        var asked: [String] = []
        client.agentRelayLogFetch = { path in
            asked.append(path)
            if path.contains("missing") { throw RelayAPIError(message: "Not found", status: 404) }
            let incoming = path.contains("received")
            return ["message_id": incoming ? "received" : "sent", "deliveries": [
                ["id": "d", "agent_id": "a", "agent_name": incoming ? name : "peer", "state": "delivered",
                 "status": "delivered", "accepted_at": at]]] as JSONObject
        }
        for row in [message("sent", "peer", false), message("received", "peer", true), message("missing", "peer", false)] {
            XCTAssertEqual(client.sessionLogReceipt(for: row, in: agent()), .unknown, "unknown until proven")
            await client.refreshSessionLogReceipt(for: row, in: agent())
        }
        let accepted = OutgoingReceipt.Settlement.accepted(at: try Date.ISO8601FormatStyle().parse(at))
        XCTAssertEqual(client.sessionLogReceipts["sent"]?.settlement, accepted)
        XCTAssertEqual(client.sessionLogReceipts["received"]?.settlement, accepted)
        XCTAssertNil(client.sessionLogReceipts["missing"])
        for row in [message("channel", "#launch", false), message("group", "", false)] {
            XCTAssertNil(client.sessionLogReceipt(for: row, in: agent()))
            await client.refreshSessionLogReceipt(for: row, in: agent())
        }
        XCTAssertEqual(asked, ["sent", "received", "missing"].map { "/messages/\($0)/deliveries" })
        client.advanceSessionGeneration()
        XCTAssertTrue(client.sessionLogReceipts.isEmpty)
    }

    func testReceiptsAreForMessagesFromThePersonOrAnAgentOnly() {
        let at = { (sender: String, counterpart: String, incoming: Bool) in
            AgentRelayLog.Message(id: "m", sender: sender, counterpart: counterpart, incoming: incoming, text: "t", date: nil)
        }
        // The agent's own sends: the other party's receipt, whoever that is.
        XCTAssertEqual(at("builder", "scout", false).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false), "scout")
        XCTAssertEqual(at("builder", "alice", false).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false), "alice")
        // Sent to the agent by the signed-in person or by another agent.
        XCTAssertEqual(at("khaliq", "khaliq", true).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false), "builder")
        XCTAssertEqual(at("khaliq", "khaliq", true).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: true), "builder",
                       "the signed-in person is never another person")
        XCTAssertEqual(at("scout", "scout", true).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false), "builder")
        // Another person's message to the agent, and messages with no single recipient.
        XCTAssertNil(at("alice", "alice", true).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: true))
        XCTAssertNil(at("builder", "#launch", false).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false))
        XCTAssertNil(at("builder", "", false).receiptRecipient(of: "builder", me: "khaliq", senderIsOtherPerson: false))
    }

    func testAnotherPersonsMessageInASessionLogIsNeverLookedUp() async throws {
        let client = RelayClient()
        guard client.usesAgentSessionLog(for: agent()) else { throw XCTSkip("Alpha-only log") }
        client.paired = true
        client.relayAgents = [agent(), RelayAgent(relay: ["id": "person-alice", "name": "alice", "type": "human", "status": "active"])]
        client.selectConversation(agent())
        var asked: [String] = []
        client.agentRelayLogFetch = { path in
            asked.append(path)
            return ["message_id": "from-alice", "deliveries": [
                ["id": "d", "agent_id": "agent-builder", "agent_name": "builder", "state": "delivered",
                 "status": "delivered", "accepted_at": "2026-10-08T12:55:15Z"]]] as JSONObject
        }
        let fromAlice = AgentRelayLog.Message(id: "from-alice", sender: "alice", counterpart: "alice", incoming: true, text: "Hi", date: nil)
        XCTAssertNil(client.sessionLogReceipt(for: fromAlice, in: agent()))
        XCTAssertFalse(client.sessionLogRecipientIsAgent(fromAlice, in: agent()))
        let settled = await client.refreshSessionLogReceipt(for: fromAlice, in: agent())
        XCTAssertTrue(settled, "nothing to ask")
        XCTAssertEqual(asked, [])
        XCTAssertNil(client.sessionLogReceipts["from-alice"])
    }

    func testAccessRefusalPurgesRelayTextAndLateWorkspaceResponseIsDiscarded() async throws {
        let client = RelayClient()
        guard client.usesAgentSessionLog(for: agent()) else { throw XCTSkip("Alpha-only log") }
        client.paired = true
        client.selectConversation(agent())
        client.agentRelayLogFetch = { path in
            if path == "/dm/conversations/all" { return self.threads }
            if path.hasPrefix("/console/") { return [JSONObject]() }
            return [self.message(1)]
        }
        await client.refreshAgentRelayLog(for: agent())
        XCTAssertEqual(client.agentRelayLog(for: agent())?.messages.count, 1)
        client.agentRelayLogFetch = { _ in throw RelayAPIError(message: "Refused", status: 403) }
        await client.refreshAgentRelayLog(for: agent())
        XCTAssertTrue(client.agentRelayLog(for: agent())?.denied == true)
        XCTAssertTrue(client.agentRelayLog(for: agent())?.messages.isEmpty == true)
        client.agentRelayLogFetch = { _ in
            client.cloudWorkspaceID = "changed-during-read"
            return self.threads
        }
        await client.refreshAgentRelayLog(for: agent())
        XCTAssertTrue(client.agentRelayLogs.isEmpty)
    }
}
