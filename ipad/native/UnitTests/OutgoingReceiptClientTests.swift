import XCTest
@testable import AgentRelayiPad

/// Drives RelayClient's outgoing receipt lookup against an in-memory
/// Relaycast (the Debug fixture hook in `api()`): no account, token or
/// network. The immutable person proofs the app does not hold yet are set
/// through the Debug overrides. Names and IDs are invented.
private let me = "unit-receipt-person"
private let peer = "unit-receipt-peer"
private let workspace = "unit-receipt-workspace"
private let conversationID = "dm_unit_receipt"
private let acceptedAt = "2026-11-01T10:02:00.000Z"

@MainActor
final class OutgoingReceiptClientTests: XCTestCase {
    /// The server, recording every request the client makes.
    private final class FakeRelay {
        var requests: [String] = []
        var participantIDs = true
        /// The peer's roster `type`.
        var peerType = "agent"
        var deliveries: Any = ["message_id": "m_mine",
                               "deliveries": [["agent_id": "a_peer", "agent_name": peer, "status": "acked", "state": "consumed",
                                               "accepted_at": acceptedAt, "acked_at": acceptedAt, "read_at": acceptedAt]]] as JSONObject

        var lookups: [String] { requests.filter { $0.hasSuffix("/deliveries") || $0.hasSuffix("/readers") } }

        func respond(_ path: String, _ method: String) -> Any? {
            requests.append(path)
            if path == "/dm/conversations" {
                let participants: [JSONObject] = participantIDs
                    ? [["agent_name": me, "agent_id": "a_me"], ["agent_name": peer, "agent_id": "a_peer"]]
                    : [["agent_name": me], ["agent_name": peer]]
                return [["id": conversationID, "participants": participants,
                         "last_message": ["id": "m_mine", "agent_id": "a_me", "agent_name": me, "text": "Invented"]] as JSONObject]
            }
            if path.hasPrefix("/dm/\(conversationID)/messages") {
                return [["id": "m_mine", "agent_name": me, "agent_id": "a_me", "text": "Invented text",
                         "created_at": "2026-11-01T10:01:00.000Z"],
                        ["id": "m_peer", "agent_name": peer, "agent_id": "a_peer", "text": "Invented text",
                         "created_at": "2026-11-01T10:00:00.000Z"]] as [JSONObject]
            }
            if path == "/messages/m_mine/deliveries" { return deliveries }
            if path == "/inbox" {
                return ["unread_channels": [JSONObject](), "mentions": [JSONObject](), "unread_dms": [JSONObject](),
                        "recent_reactions": [JSONObject]()] as JSONObject
            }
            if path.hasPrefix("/agents?") || path == "/agents" {
                return [["name": peer, "type": peerType, "status": "online"] as JSONObject]
            }
            if path == "/nodes" || path == "/channels" || path.hasSuffix("/readers") { return [JSONObject]() }
            return JSONObject()
        }
    }

    /// Holds the deliveries answer in flight until opened.
    @MainActor private final class Gate {
        private var held: CheckedContinuation<Void, Never>?
        private var waiter: CheckedContinuation<Void, Never>?
        private(set) var entered = false

        func enter() async {
            entered = true
            waiter?.resume()
            waiter = nil
            await withCheckedContinuation { held = $0 }
        }

        func untilEntered() async {
            guard !entered else { return }
            await withCheckedContinuation { waiter = $0 }
        }

        func open() {
            held?.resume()
            held = nil
        }
    }

    private let person = OutgoingAuthor(personID: "a_me", workspaceID: workspace)!
    private var server = FakeRelay()
    private var savedName: String?
    private var savedPushToken: String?
    private var client: RelayClient!

    override func setUp() async throws {
        savedName = UserDefaults.standard.string(forKey: "relay.mobileName")
        UserDefaults.standard.set(me, forKey: "relay.mobileName")
        savedPushToken = RelayPushState.shared.token
        RelayPushState.shared.token = nil
        server = FakeRelay()
        let server = server
        RelayUITestFixture.unitTestResponder = { path, method, _ in server.respond(path, method) }
        client = RelayClient()
        client.paired = true
        client.cloudWorkspaceID = workspace
        client.isAppActive = { false }
        client.notificationCenter = RelayNotificationCenter(delivered: { [] }, remove: { _ in }, post: { _ in })
    }

    override func tearDown() async throws {
        RelayUITestFixture.unitTestResponder = nil
        client = nil
        RelayPushState.shared.token = savedPushToken
        if let savedName { UserDefaults.standard.set(savedName, forKey: "relay.mobileName") }
        else { UserDefaults.standard.removeObject(forKey: "relay.mobileName") }
    }

    /// Opens the conversation with its history loaded (which runs the row's
    /// own lookup), then clears the request log.
    private func openConversation() async throws -> RelayAgent {
        await client.refresh()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == peer })
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        XCTAssertEqual(client.messages.last(where: \.mine)?.id, "m_mine")
        return agent
    }

    /// The proofs a send through this app under the proven person would capture.
    private func proveSentByPerson() {
        client.signedInAuthorOverride = person
        client.sentAuthorOverrides = ["m_mine": person]
    }

    // MARK: The normal path

    func testAcceptedRowForTheExactRecipientShowsAcceptedAfterOneLookup() async throws {
        proveSentByPerson()
        let agent = try await openConversation()
        XCTAssertEqual(server.lookups, ["/messages/m_mine/deliveries"], "the history load's own lookup, once")
        XCTAssertEqual(client.outgoingReceiptBinding(for: agent)?.recipient, OutgoingRecipient(name: peer, agentID: "a_peer"))
        XCTAssertEqual(client.deliveryLabel(to: agent), "Accepted")

        let again = await client.refreshDelivery(for: agent)
        XCTAssertFalse(again, "an agent's accepted row may still gain an explicit consume")
        XCTAssertEqual(server.lookups, ["/messages/m_mine/deliveries", "/messages/m_mine/deliveries"],
                       "one lookup per refresh, never /readers")
        XCTAssertEqual(client.deliveryLabel(to: agent), "Accepted")
    }

    func testUnboundRowsMakeNoRequest() async throws {
        // As the app is today: no immutable person proof.
        var agent = try await openConversation()
        var done = await client.refreshDelivery(for: agent)
        XCTAssertTrue(done, "nothing can be asked, so polling stops")
        XCTAssertTrue(server.lookups.isEmpty)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")

        // A proven person, but a history row this app did not send.
        client.signedInAuthorOverride = person
        done = await client.refreshDelivery(for: agent)
        XCTAssertFalse(done)
        XCTAssertTrue(server.lookups.isEmpty)

        // No immutable recipient ID in the conversation record: no name fallback.
        server.participantIDs = false
        client.sentAuthorOverrides = ["m_mine": person]
        client.selectConversation(nil)
        agent = try await openConversation()
        XCTAssertNil(client.outgoingReceiptBinding(for: agent))
        XCTAssertTrue(server.lookups.isEmpty)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")
    }

    // MARK: Explicit consume

    private func evidence(_ kind: String, adapter: String = "unit-adapter") -> JSONObject {
        ["message_id": "m_mine", "evidence_id": "e_\(kind)", "kind": kind, "adapter": adapter, "session_id": "s_unit",
         "turn_id": "t_unit", "source_at": NSNull(), "source_authority": NSNull(), "observed_at": acceptedAt,
         "delivery_id": "d_unit", "recipient_agent_id": "a_peer", "recorded_at": acceptedAt]
    }

    private func consumedAnswer(settlement: Any? = nil, consume: Any? = nil, agentID: String = "a_peer",
                                message: String = "m_mine") -> JSONObject {
        var row: JSONObject = ["id": "d_unit", "agent_id": agentID, "agent_name": peer, "status": "acked", "state": "delivered",
                               "accepted_at": acceptedAt, "acked_at": acceptedAt, "read_at": acceptedAt]
        row["settlement"] = settlement ?? evidence("native_accepted")
        row["explicit_consume"] = consume ?? evidence("explicit_consume")
        return ["message_id": message, "deliveries": [row]]
    }

    func testProvenConsumeForAnAgentShowsRead() async throws {
        server.deliveries = consumedAnswer()
        proveSentByPerson()
        let agent = try await openConversation()
        XCTAssertEqual(client.deliveryLabel(to: agent), "Read")
        XCTAssertEqual(server.lookups, ["/messages/m_mine/deliveries"])
        let again = await client.refreshDelivery(for: agent)
        XCTAssertTrue(again, "consumed: nothing more to ask")
        XCTAssertEqual(server.lookups.count, 1)
    }

    func testProvenConsumeForAPersonIsOnlyAccepted() async throws {
        server.peerType = "human"
        server.deliveries = consumedAnswer()
        proveSentByPerson()
        let agent = try await openConversation()
        XCTAssertEqual(client.outgoingReceiptBinding(for: agent)?.recipientIsAgent, false)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Accepted")
    }

    func testOlderMalformedOrMismatchedEvidenceIsNeverRead() async throws {
        var older = consumedAnswer()
        var rows = older["deliveries"] as! [JSONObject]
        rows[0]["settlement"] = nil
        rows[0]["explicit_consume"] = nil
        older["deliveries"] = rows
        var malformed = evidence("explicit_consume")
        malformed["recorded_at"] = nil
        let cases: [(JSONObject, String)] = [
            (older, "Accepted"),
            (consumedAnswer(consume: malformed), "Accepted"),
            (consumedAnswer(consume: evidence("explicit_consume", adapter: "unit-adapter-2")), "Accepted"),
            (consumedAnswer(agentID: "a_impostor"), "Sent"),
            (consumedAnswer(message: "m_other"), "Sent"),
        ]
        for (answer, expected) in cases {
            server.deliveries = answer
            // A new generation: no receipt kept from the case before.
            client.advanceSessionGeneration()
            proveSentByPerson()
            client.selectConversation(nil)
            let agent = try await openConversation()
            XCTAssertEqual(client.deliveryLabel(to: agent), expected, "\(answer)")
        }
    }

    func testProvenConsumeArrivingAfterAnIdentityChangeIsDropped() async throws {
        let agent = try await openConversation()
        server.deliveries = consumedAnswer()
        proveSentByPerson()
        let applied = await heldLookup(agent) { client.advanceSessionGeneration() }
        XCTAssertFalse(applied)
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")

        // The same answer in the current generation is applied.
        client.deliveriesOverride = nil
        let current = await client.refreshDelivery(for: agent)
        XCTAssertTrue(current)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Read")
    }

    // MARK: Mismatch

    func testWrongMessageOrRecipientInTheAnswerStaysSent() async throws {
        let wrongMessage: JSONObject = ["message_id": "m_other", "deliveries": [["agent_id": "a_peer", "agent_name": peer,
                                                                                  "state": "delivered", "accepted_at": acceptedAt]]]
        let wrongRecipient: JSONObject = ["message_id": "m_mine", "deliveries": [["agent_id": "a_impostor", "agent_name": peer,
                                                                                   "state": "delivered", "accepted_at": acceptedAt]]]
        let echoed: JSONObject = ["message_id": "m_mine", "deliveries": [["agent_id": "a_me", "agent_name": me,
                                                                           "state": "delivered", "accepted_at": acceptedAt]]]
        let socketOnly: JSONObject = ["message_id": "m_mine", "deliveries": [["agent_id": "a_peer", "agent_name": peer,
                                                                               "status": "delivered", "state": "queued"]]]
        for answer in [wrongMessage, wrongRecipient, echoed, socketOnly] {
            server.deliveries = answer
            client.advanceSessionGeneration()
            proveSentByPerson()
            client.selectConversation(nil)
            let agent = try await openConversation()
            if case .accepted = client.outgoingReceipt(for: agent).settlement { XCTFail("accepted from \(answer)") }
            XCTAssertEqual(client.deliveryLabel(to: agent), "Sent", "\(answer)")
        }
        XCTAssertFalse(server.lookups.contains { $0.hasSuffix("/readers") })
    }

    // MARK: Failures

    func testFailedOrUnavailableLookupStaysUnknownAfterOneLogicalLookup() async throws {
        let agent = try await openConversation()
        proveSentByPerson()
        let failures: [Error] = [
            RelayAPIError(message: "Invented", status: 404, code: "route_not_found"),
            RelayAPIError(message: "Invented", status: 404, code: "message_not_found"),
            RelayAPIError(message: "Invented", status: 401),
            RelayAPIError(message: "Invented", status: 403),
            RelayAPIError(message: "Invented", status: 503),
            URLError(.notConnectedToInternet),
        ]
        for failure in failures {
            var calls = 0
            client.deliveriesOverride = { _ in
                calls += 1
                throw failure
            }
            let done = await client.refreshDelivery(for: agent)
            XCTAssertFalse(done)
            XCTAssertEqual(calls, 1, "one logical lookup: \(failure)")
            XCTAssertTrue(client.outgoingReceipts.isEmpty, "nothing cached: \(failure)")
            XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")
        }
        XCTAssertTrue(server.lookups.isEmpty, "no request under another route or credential")

        // The failure was not final.
        client.deliveriesOverride = nil
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(server.lookups, ["/messages/m_mine/deliveries"])
        XCTAssertEqual(client.deliveryLabel(to: agent), "Accepted")
    }

    // MARK: Stale answers

    private func heldLookup(_ agent: RelayAgent, meanwhile change: () -> Void) async -> Bool {
        let gate = Gate()
        let answer = server.deliveries
        client.deliveriesOverride = { _ in
            await gate.enter()
            return answer
        }
        let lookup = Task { await client.refreshDelivery(for: agent) }
        await gate.untilEntered()
        change()
        gate.open()
        return await lookup.value
    }

    func testAnswerAfterAnIdentitySwitchIsDropped() async throws {
        let agent = try await openConversation()
        proveSentByPerson()
        let applied = await heldLookup(agent) { client.advanceSessionGeneration() }
        XCTAssertFalse(applied, "an answer requested at generation N is not applied at N+1")
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
        XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")
    }

    func testAnswerAfterThePersonChangedIsDropped() async throws {
        let agent = try await openConversation()
        proveSentByPerson()
        let applied = await heldLookup(agent) {
            client.signedInAuthorOverride = OutgoingAuthor(personID: "a_other_person", workspaceID: workspace)
        }
        XCTAssertFalse(applied)
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
        client.signedInAuthorOverride = person
        XCTAssertEqual(client.deliveryLabel(to: agent), "Sent")
    }

    func testAnswerAfterAWorkspaceChangeIsDropped() async throws {
        let agent = try await openConversation()
        proveSentByPerson()
        let applied = await heldLookup(agent) {
            client.signedInAuthorOverride = OutgoingAuthor(personID: "a_me", workspaceID: "unit-receipt-workspace-2")
        }
        XCTAssertFalse(applied)
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }

    func testAnswerAfterAnotherChatOpenedIsDropped() async throws {
        let agent = try await openConversation()
        proveSentByPerson()
        let applied = await heldLookup(agent) { client.selectConversation(nil) }
        XCTAssertFalse(applied)
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }
}
