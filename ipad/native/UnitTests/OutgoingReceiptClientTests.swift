import Security
import XCTest
@testable import AgentRelayiPad

/// A synthetic Cloud and Relaycast for the outgoing receipt path, behind
/// URLSession: every request is answered here and recorded with its bearer
/// token, so nothing leaves the test host. Names, IDs and tokens are invented.
final class ReceiptNetwork: URLProtocol {
    static let workspaceID = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d"
    static let relaycast = "https://receipts-relay.example"
    static let workspaceKey = "rk_live_receiptsreceiptsrec01"
    static let me = "unit-receipt-person"
    static let personID = "agent-receipt-person"
    static let peer = "unit-receipt-peer"
    static let peerID = "agent-receipt-peer"
    static let thread = "dm_unit_receipt"

    struct Seen: Equatable {
        let method: String
        let path: String
        let token: String
    }

    /// What the server answers; set by the test, read on URLSession's threads.
    final class State: @unchecked Sendable {
        private let lock = NSLock()
        private var _seen: [Seen] = []
        /// Credential answers in order; the last repeats.
        var credentials: [[String: Any]] = []
        private var credentialIndex = 0
        /// The peer's roster `type`; nil leaves it out.
        var peerType: String? = "human"
        /// Newest first, as Relaycast returns them.
        var history: [[String: Any]] = []
        var sendAnswer: [String: Any] = [:]
        /// Thread pages keyed by message id, with "|after=<cursor>" for later pages.
        var threadPages: [String: JSONObject] = [:]
        /// The signed-in person is not a participant of these synthetic DMs.
        var outsiderThreadIDs: Set<String> = []
        /// The deliveries answer for a request's token: status and body, or nil for offline.
        var deliveries: @Sendable (_ token: String) -> (Int, Any)? = { _ in (404, ["error": ["code": "route_not_found"]]) }
        var holdDeliveries = false
        /// History reads: held until released, or failing with a 503.
        var holdHistory = false
        var historyFails = false
        /// Whether the conversation record carries the participants' agent IDs.
        var participantIDs = true
        private var held: [DispatchSemaphore] = []
        /// Requests started and not yet answered or cancelled.
        private var loading: Set<ObjectIdentifier> = []
        /// Conversation list reads answered 401 for this token.
        var refuseConversationsFor: String?
        /// Relaycast requests answered 401, by method, path and token.
        var refuse: @Sendable (_ method: String, _ path: String, _ token: String) -> Bool = { _, _, _ in false }
        /// Holds Cloud credential answers until released.
        var holdCredentials = false
        /// The conversation record names the peer's message as its last one,
        /// unread in /inbox.
        var unreadPeerMessage = false

        var seen: [Seen] { lock.withLock { _seen } }
        var heldCount: Int { lock.withLock { held.count } }
        var inFlight: Int { lock.withLock { loading.count } }
        func record(_ request: Seen) { lock.withLock { _seen.append(request) } }
        func began(_ request: ObjectIdentifier) { lock.withLock { _ = loading.insert(request) } }
        func ended(_ request: ObjectIdentifier) { lock.withLock { _ = loading.remove(request) } }
        func nextCredential() -> [String: Any] {
            lock.withLock {
                let answer = credentials[min(credentialIndex, credentials.count - 1)]
                credentialIndex += 1
                return answer
            }
        }
        func hold() -> DispatchSemaphore {
            let gate = DispatchSemaphore(value: 0)
            lock.withLock { held.append(gate) }
            return gate
        }
        func release() { lock.withLock { held.forEach { $0.signal() }; held = [] } }
        /// Answers the most recently held lookup.
        func releaseNewest() { lock.withLock { held.popLast()?.signal() } }
        /// Answers the earliest held lookup.
        func releaseOldest() { lock.withLock { if !held.isEmpty { held.removeFirst().signal() } } }
    }

    nonisolated(unsafe) static var state = State()

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() { Self.state.ended(ObjectIdentifier(self)) }

    override func startLoading() {
        let state = Self.state
        let url = request.url!
        let token = (request.value(forHTTPHeaderField: "Authorization") ?? "").replacingOccurrences(of: "Bearer ", with: "")
        let method = request.httpMethod ?? "GET"
        let host = url.host ?? ""
        let path = host == "receipts-relay.example" ? String(url.path.dropFirst("/v1".count)) : url.path
        state.record(Seen(method: method, path: path, token: token))
        state.began(ObjectIdentifier(self))
        let ok = { (data: Any) -> (Int, Any)? in (200, ["ok": true, "data": data]) }
        if host == "receipts-relay.example", state.refuse(method, path, token) {
            respond((401, ["error": ["code": "unauthorized"]]))
            return
        }
        let answer: (Int, Any)?
        switch (host, path) {
        case (URL(string: RelaySite.current.apiOrigin)!.host!, "/cloud/api/v1/auth/whoami"):
            answer = (200, ["user": ["name": "Unit Person"], "currentWorkspace": ["id": Self.workspaceID]])
        case (URL(string: RelaySite.current.apiOrigin)!.host!, "/cloud/api/v1/workspaces/\(Self.workspaceID)/resolve"):
            answer = (200, ["relaycastApiKey": Self.workspaceKey, "name": "Unit Workspace",
                            "urls": ["relaycastUrl": Self.relaycast]])
        case (URL(string: RelaySite.current.apiOrigin)!.host!, "/cloud/api/v1/workspaces/\(Self.workspaceID)/messaging/identity/credential"):
            if state.holdCredentials {
                let gate = state.hold()
                DispatchQueue.global().async { [self] in
                    gate.wait()
                    self.respond((200, ["identity": state.nextCredential()]))
                }
                return
            }
            answer = (200, ["identity": state.nextCredential()])
        case ("receipts-relay.example", "/dm/conversations"):
            if let refused = state.refuseConversationsFor, refused == token {
                answer = (401, ["error": ["code": "unauthorized"]])
            } else {
                let participants: [[String: Any]] = state.participantIDs
                    ? [["agent_name": Self.me, "agent_id": Self.personID], ["agent_name": Self.peer, "agent_id": Self.peerID]]
                    : [["agent_name": Self.me], ["agent_name": Self.peer]]
                var thread: [String: Any] = ["id": Self.thread, "participants": participants]
                if state.unreadPeerMessage {
                    thread["last_message"] = ["id": "m_peer", "agent_id": Self.peerID, "agent_name": Self.peer, "text": "Invented"]
                }
                answer = ok([thread])
            }
        case ("receipts-relay.example", "/dm/\(Self.thread)/messages"):
            if state.holdHistory {
                let gate = state.hold()
                DispatchQueue.global().async { [self] in
                    gate.wait()
                    self.respond(ok(state.history))
                }
                return
            }
            answer = state.historyFails ? (503, ["error": ["code": "unavailable"]]) : ok(state.history)
        case ("receipts-relay.example", "/dm") where method == "POST":
            let sent = state.sendAnswer
            if let message = sent["message"] as? [String: Any] {
                state.history.insert(message.merging(["agent_name": Self.me, "text": "Invented text",
                                                      "created_at": "2026-11-01T10:05:00.000Z"]) { old, _ in old }, at: 0)
            }
            answer = ok(sent)
        case ("receipts-relay.example", let path) where path.hasPrefix("/messages/") && path.hasSuffix("/replies"):
            let id = String(path.dropFirst("/messages/".count).dropLast("/replies".count))
            if state.outsiderThreadIDs.contains(id), token != Self.workspaceKey {
                // Match Relaycast hideDmMessageFromOutsiders, including the 404.
                answer = (404, ["error": ["code": "message_not_found", "message": "Message not found"]])
            } else if method == "POST" {
                answer = token == Self.workspaceKey
                    ? (403, ["error": ["code": "agent_token_required"]])
                    : ok(["id": "thread_reply", "thread_id": id, "text": "Reply", "agent_name": Self.me])
            } else {
                let after = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "after" }?.value
                let pageKey = id + (after.map { "|after=" + $0 } ?? "")
                answer = ok(state.threadPages[pageKey] ?? [:])
            }
        case ("receipts-relay.example", let path) where path.hasPrefix("/messages/") && path.hasSuffix("/deliveries"):
            if state.holdDeliveries {
                let gate = state.hold()
                DispatchQueue.global().async { [self] in
                    gate.wait()
                    self.respond(state.deliveries(token))
                }
                return
            }
            answer = state.deliveries(token)
        case ("receipts-relay.example", let path) where path.hasPrefix("/agents"):
            var entry: [String: Any] = ["name": Self.peer, "status": "online"]
            if let type = state.peerType { entry["type"] = type }
            answer = path == "/agents" ? ok([entry]) : ok([String: Any]())
        case ("receipts-relay.example", "/inbox"):
            let unread: [[String: Any]] = state.unreadPeerMessage
                ? [["conversation_id": Self.thread, "from": Self.peer, "unread_count": 1,
                    "last_message": ["id": "m_peer", "text": "Invented"]]] : []
            answer = ok(["unread_channels": [], "mentions": [], "unread_dms": unread, "recent_reactions": []])
        case ("receipts-relay.example", _):
            answer = ok([Any]())
        default:
            answer = (404, ["error": ["code": "not_found"]])
        }
        respond(answer)
    }

    private func respond(_ answer: (Int, Any)?) {
        guard let (status, body) = answer else {
            client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
            Self.state.ended(ObjectIdentifier(self))
            return
        }
        let data = (try? JSONSerialization.data(withJSONObject: body)) ?? Data()
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                       headerFields: ["Content-Type": "application/json"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
        Self.state.ended(ObjectIdentifier(self))
    }
}

/// The outgoing row's receipt through the production path: a saved Cloud
/// sign-in whose credential answer carries the person's agent ID, a send,
/// the deliveries lookup under that person's token, and the row's label.
@MainActor
final class OutgoingReceiptClientTests: XCTestCase {
    private static var service: String { Bundle.main.bundleIdentifier! }
    private static let secureKeys = ["cloudRefreshToken", "cloudAccessToken", "cloudAccessExpiresAt", "agentToken",
                                     "messagingAgentID", "workspaceKey", "relaycastURL", "cloudPendingDeviceCode",
                                     "cloudPendingExpiresAt", "cloudPendingUserCode", "cloudPendingURL", "cloudPendingVerifier",
                                     "cloudPendingInterval", "cloudClientKind", "cloudGrantWorkspaceID"]
    private static let defaultsKeys = ["relay.messagingIdentitySource", "relay.workspaceID", "relay.mobileName",
                                       "relay.accountName", "relay.workspaceName", "relay.mobileIdentity"]
    private var savedSecure: [String: String?] = [:]
    private var savedDefaults: [String: Any?] = [:]
    private var savedPushToken: String?
    private var client: RelayClient!
    private var net: ReceiptNetwork.State { ReceiptNetwork.state }
    private let acceptedAt = "2026-11-01T10:06:00.000Z"
    private let firstToken = "at_live_receipts_first"

    // The app's keychain item, written the way the app writes it.
    private func query(_ key: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: Self.service,
         kSecAttrAccount as String: key]
    }
    private func readSecure(_ key: String) -> String? {
        var item: CFTypeRef?
        var search = query(key)
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let status = SecItemCopyMatching(search as CFDictionary, &item)
        if status == errSecMissingEntitlement { return UserDefaults.standard.string(forKey: "relay.simulator.\(key)") }
        return (item as? Data).flatMap { String(data: $0, encoding: .utf8) }
    }
    private func writeSecure(_ value: String?, for key: String) {
        SecItemDelete(query(key) as CFDictionary)
        UserDefaults.standard.removeObject(forKey: "relay.simulator.\(key)")
        guard let value else { return }
        var item = query(key)
        item[kSecValueData as String] = Data(value.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        if SecItemAdd(item as CFDictionary, nil) == errSecMissingEntitlement {
            UserDefaults.standard.set(value, forKey: "relay.simulator.\(key)")
        }
    }

    override func setUp() async throws {
        for key in Self.secureKeys { savedSecure.updateValue(readSecure(key), forKey: key) }
        for key in Self.defaultsKeys { savedDefaults.updateValue(UserDefaults.standard.object(forKey: key), forKey: key) }
        for key in Self.secureKeys { writeSecure(nil, for: key) }
        savedPushToken = RelayPushState.shared.token
        RelayPushState.shared.token = nil
        ReceiptNetwork.state = ReceiptNetwork.State()
        net.credentials = [credential(token: firstToken)]
        net.history = [message("m_peer", from: ReceiptNetwork.peer, id: ReceiptNetwork.peerID)]
        URLProtocol.registerClass(ReceiptNetwork.self)
    }

    override func tearDown() async throws {
        RelayClient.clearFailingSecureWrites()
        client?.selectConversation(nil)
        // Work a test leaves running (a send's history reload, a sign-in's
        // refresh) finishes against the synthetic network before the saved
        // keychain and defaults are put back, never against a real one or
        // after them.
        // Held requests are released first. Then the network must stay quiet
        // (nothing in flight and no new request for about 150 ms), not just
        // reach zero in flight once: work between requests (a resend after a
        // refresh, a send's history reload, a continuation that stores the
        // token) is still running then. Bounded at about 2 s so a stuck
        // request cannot hang the suite.
        net.release()
        await waitUntilQuiet()
        client = nil
        net.release()
        URLProtocol.unregisterClass(ReceiptNetwork.self)
        RelayPushState.shared.token = savedPushToken
        for (key, value) in savedSecure { writeSecure(value, for: key) }
        for (key, value) in savedDefaults {
            if let value { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    private func credential(token: String, agentID: String? = ReceiptNetwork.personID) -> [String: Any] {
        var identity: [String: Any] = ["name": ReceiptNetwork.me, "token": token, "relaycastUrl": ReceiptNetwork.relaycast]
        if let agentID { identity["agentId"] = agentID }
        return identity
    }

    private func message(_ id: String, from name: String, id authorID: String) -> [String: Any] {
        ["id": id, "agent_name": name, "agent_id": authorID, "text": "Invented text", "created_at": "2026-11-01T10:00:00.000Z"]
    }

    private func acceptedRow(message: String, delivery: String = "d_sent", agentID: String = ReceiptNetwork.peerID,
                             extra: [String: Any] = [:]) -> [String: Any] {
        let row: [String: Any] = ["id": delivery, "agent_id": agentID, "agent_name": ReceiptNetwork.peer, "status": "delivered",
                                  "state": "delivered", "accepted_at": acceptedAt]
        return ["message_id": message, "deliveries": [row.merging(extra) { $1 }]]
    }

    /// A saved Cloud sign-in finished the way the app finishes one.
    private func signIn() async {
        let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(3_600))
        writeSecure("refresh-receipts", for: "cloudRefreshToken")
        writeSecure("access-receipts", for: "cloudAccessToken")
        writeSecure(expires, for: "cloudAccessExpiresAt")
        UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
        client = RelayClient()
        client.isAppActive = { false }
        client.notificationCenter = RelayNotificationCenter(delivered: { [] }, remove: { _ in }, post: { _ in })
        await client.resumePendingSignIn()
    }

    private func openConversation() async throws -> RelayAgent {
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer }, "the conversation is listed")
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        return agent
    }

    private func waitUntil(_ condition: () -> Bool) async {
        for _ in 0..<500 where !condition() { try? await Task.sleep(for: .milliseconds(10)) }
    }

    /// Waits for about 150 ms with nothing in flight and no new request,
    /// for at most about 2 s.
    private func waitUntilQuiet() async {
        var quiet = 0
        var lastSeen = net.seen.count
        for _ in 0..<200 where quiet < 15 {
            try? await Task.sleep(for: .milliseconds(10))
            let seen = net.seen.count
            if net.inFlight == 0 && seen == lastSeen {
                quiet += 1
            } else {
                quiet = 0
                lastSeen = seen
            }
        }
    }

    private var lookups: [ReceiptNetwork.Seen] { net.seen.filter { $0.path.hasSuffix("/deliveries") } }
    private var readers: [ReceiptNetwork.Seen] { net.seen.filter { $0.path.hasSuffix("/readers") } }
    /// Requests under the workspace key, or another credential than the person's.
    private var workspaceKeyLookups: [ReceiptNetwork.Seen] { lookups.filter { $0.token == ReceiptNetwork.workspaceKey } }

    // MARK: Send, lookup, label

    func testASendIsAcceptedForTheExactRecipient() async throws {
        await signIn()
        XCTAssertTrue(client.paired)
        net.sendAnswer = ["message": ["id": "m_sent", "agent_id": ReceiptNetwork.personID],
                          "delivery": ["id": "d_sent", "agent_id": ReceiptNetwork.peerID]]
        let row = acceptedRow(message: "m_sent")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        let agent = try await openConversation()
        XCTAssertTrue(lookups.isEmpty, "the peer's own message is never looked up")

        let outcome = await client.send("Invented text", attachments: [], to: agent)
        XCTAssertEqual(outcome, .accepted(messageID: "m_sent"))
        await waitUntil { client.deliveryWord(to: agent) == "Delivered" }

        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        XCTAssertEqual(lookups, [.init(method: "GET", path: "/messages/m_sent/deliveries", token: firstToken)],
                       "one lookup, as the person who sent it")
        XCTAssertTrue(readers.isEmpty)
        XCTAssertEqual(client.outgoingReceiptBinding(for: agent)?.delivery, "d_sent")
    }

    func testTheRowMustBeTheDeliveryTheSendNamed() async throws {
        await signIn()
        net.sendAnswer = ["message": ["id": "m_sent", "agent_id": ReceiptNetwork.personID], "delivery": ["id": "d_sent"]]
        let row = acceptedRow(message: "m_sent", delivery: "d_other")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        let agent = try await openConversation()
        _ = await client.send("Invented text", attachments: [], to: agent)
        await waitUntil { !self.lookups.isEmpty }
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertFalse(lookups.isEmpty)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }

    /// A history row of the person's with fully valid consume evidence.
    private func consumeAnswer(delivery: String = "d_mine") -> [String: Any] {
        let at = acceptedAt
        let evidence = { (kind: String) -> [String: Any] in
            ["message_id": "m_mine", "evidence_id": "e_\(kind)", "kind": kind, "adapter": "unit-adapter",
             "session_id": "s_unit", "turn_id": NSNull(), "source_at": NSNull(), "source_authority": NSNull(),
             "observed_at": at, "delivery_id": delivery, "recipient_agent_id": ReceiptNetwork.peerID,
             "recorded_at": at]
        }
        return acceptedRow(message: "m_mine", delivery: delivery, extra: [
            "settlement": evidence("native_accepted"), "explicit_consume": evidence("explicit_consume")])
    }

    private func labelWithConsumeEvidence() async throws -> String {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let row = consumeAnswer()
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        await signIn()
        let agent = try await openConversation()
        XCTAssertEqual(lookups.map(\.token), [firstToken])
        return client.deliveryWord(to: agent)
    }

    func testReadOnlyForARecipientTypedAsAnAgent() async throws {
        net.peerType = "agent"
        let label = try await labelWithConsumeEvidence()
        XCTAssertEqual(label, "Read")
    }

    func testReadIsNotShownForAPerson() async throws {
        net.peerType = "human"
        let label = try await labelWithConsumeEvidence()
        XCTAssertEqual(label, "Delivered")
    }

    func testReadIsNotShownWhenTheRosterStatesNoType() async throws {
        net.peerType = nil
        let label = try await labelWithConsumeEvidence()
        XCTAssertEqual(label, "Delivered")
    }

    func testReadIsNotShownWhenTheTypeIsUnrecognised() async throws {
        net.peerType = "service"
        let label = try await labelWithConsumeEvidence()
        XCTAssertEqual(label, "Delivered")
    }

    // MARK: Which row

    func testARowWithoutAnIDStaysSent() async throws {
        var answer = rows([("d_one", true)], message: "m_mine")
        var entries = answer["deliveries"] as! [[String: Any]]
        entries[0]["id"] = nil
        answer["deliveries"] = entries
        let label = try await historyLabel(answer)
        XCTAssertEqual(label, "Sent")
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }

    private func rows(_ rows: [(id: String, accepted: Bool)], message: String) -> [String: Any] {
        ["message_id": message, "deliveries": rows.map { row -> [String: Any] in
            var entry: [String: Any] = ["id": row.id, "agent_id": ReceiptNetwork.peerID, "agent_name": ReceiptNetwork.peer,
                                        "status": "delivered", "state": row.accepted ? "delivered" : "queued"]
            if row.accepted { entry["accepted_at"] = acceptedAt }
            return entry
        }]
    }

    /// A history row of the person's (no delivery named), answered with `answer`.
    private func historyLabel(_ answer: [String: Any]) async throws -> String {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        net.deliveries = { _ in (200, ["ok": true, "data": answer]) }
        await signIn()
        let agent = try await openConversation()
        XCTAssertEqual(lookups.count, 1)
        return client.deliveryWord(to: agent)
    }

    func testWithoutANamedDeliveryOneRowIsAccepted() async throws {
        let label = try await historyLabel(rows([("d_one", true)], message: "m_mine"))
        XCTAssertEqual(label, "Delivered")
    }

    func testWithoutANamedDeliveryAnAcceptedAndAQueuedRowAreAmbiguous() async throws {
        let label = try await historyLabel(rows([("d_one", true), ("d_two", false)], message: "m_mine"))
        XCTAssertEqual(label, "Sent")
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }

    func testWithoutANamedDeliveryTwoAcceptedRowsAreAmbiguous() async throws {
        let label = try await historyLabel(rows([("d_one", true), ("d_two", true)], message: "m_mine"))
        XCTAssertEqual(label, "Sent")
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
    }

    private func sentLabel(_ answer: [String: Any]) async throws -> String {
        await signIn()
        net.sendAnswer = ["message": ["id": "m_sent", "agent_id": ReceiptNetwork.personID], "delivery": ["id": "d_sent"]]
        net.deliveries = { _ in (200, ["ok": true, "data": answer]) }
        let agent = try await openConversation()
        _ = await client.send("Invented text", attachments: [], to: agent)
        await waitUntil { !self.lookups.isEmpty }
        try? await Task.sleep(for: .milliseconds(100))
        return client.deliveryWord(to: agent)
    }

    func testANamedDeliverySelectsItsAcceptedRow() async throws {
        let label = try await sentLabel(rows([("d_other", false), ("d_sent", true)], message: "m_sent"))
        XCTAssertEqual(label, "Delivered")
    }

    func testANamedDeliveryDecidesEvenWhenAnotherRowIsAccepted() async throws {
        let label = try await sentLabel(rows([("d_other", true), ("d_sent", false)], message: "m_sent"))
        XCTAssertEqual(label, "Sent")
    }

    func testTheRowReadFirstCannotBeReplacedByAnother() async throws {
        net.peerType = "agent"
        let label = try await historyLabel(rows([("d_one", true)], message: "m_mine"))
        XCTAssertEqual(label, "Delivered")
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        // A later answer with a different single row, even one with a
        // proven consume, does not replace the row read first: the pinned
        // row is gone from that answer, so the receipt is withdrawn to the
        // send state, and the other row is never used.
        let other = consumeAnswer(delivery: "d_two")
        net.deliveries = { _ in (200, ["ok": true, "data": other]) }
        let settled = await client.refreshDelivery(for: agent)
        XCTAssertFalse(settled)
        XCTAssertEqual(lookups.count, 2)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
        // The same row with a proven consume does.
        let same = consumeAnswer(delivery: "d_one")
        net.deliveries = { _ in (200, ["ok": true, "data": same]) }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
    }

    // MARK: Rows that are never looked up

    func testACredentialWithoutAnAgentIDPairsNothingAndAsksNothing() async throws {
        net.credentials = [credential(token: firstToken, agentID: nil)]
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        await signIn()
        XCTAssertFalse(client.paired, "the app already refuses a credential without agentId")
        XCTAssertTrue(lookups.isEmpty)
    }

    func testAHistoryRowBindsOnlyByThePersonsAgentID() async throws {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: "agent-receipt-recreated"), at: 0)
        let row = acceptedRow(message: "m_mine")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        await signIn()
        var agent = try await openConversation()
        XCTAssertNil(client.outgoingReceiptBinding(for: agent), "same name, another sender agent")
        XCTAssertTrue(lookups.isEmpty)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")

        // The same row authored by the person's own agent ID is looked up;
        // with no send record, message and recipient decide.
        net.history[0] = message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID)
        client.selectConversation(nil)
        agent = try await openConversation()
        XCTAssertEqual(lookups.map(\.token), [firstToken])
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
    }

    func testARelaunchWithATokenButNoStoredAgentIDAsksNothing() async throws {
        // As an older build left it: paired through Cloud, no person agent ID.
        writeSecure(ReceiptNetwork.workspaceKey, for: "workspaceKey")
        writeSecure(firstToken, for: "agentToken")
        writeSecure(ReceiptNetwork.relaycast, for: "relaycastURL")
        UserDefaults.standard.set("cloud", forKey: "relay.messagingIdentitySource")
        UserDefaults.standard.set(ReceiptNetwork.workspaceID, forKey: "relay.workspaceID")
        UserDefaults.standard.set(ReceiptNetwork.me, forKey: "relay.mobileName")
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let row = acceptedRow(message: "m_mine")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        client = RelayClient()
        client.isAppActive = { false }
        client.notificationCenter = RelayNotificationCenter(delivered: { [] }, remove: { _ in }, post: { _ in })
        XCTAssertTrue(client.paired)
        await client.refresh()
        let agent = try await openConversation()
        XCTAssertNil(client.outgoingReceiptBinding(for: agent))
        XCTAssertTrue(lookups.isEmpty)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    // MARK: Refused, unavailable and offline lookups

    /// Opens a conversation whose latest row is the person's own, answering
    /// its one lookup with `answer`.
    private func lookUp(_ answer: @escaping @Sendable (String) -> (Int, Any)?) async throws -> RelayAgent {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        net.deliveries = answer
        await signIn()
        return try await openConversation()
    }

    private func assertUnknown(_ agent: RelayAgent, lookups expected: [String], file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent", file: file, line: line)
        XCTAssertTrue(client.outgoingReceipts.isEmpty, "nothing cached", file: file, line: line)
        XCTAssertEqual(lookups.map(\.token), expected, file: file, line: line)
        XCTAssertTrue(workspaceKeyLookups.isEmpty, "never the workspace key", file: file, line: line)
        XCTAssertTrue(readers.isEmpty, "never /readers", file: file, line: line)
    }

    func testAnUnsupportedRouteIsUnknownAfterOneLookup() async throws {
        let agent = try await lookUp { _ in (404, ["error": ["code": "route_not_found"]]) }
        assertUnknown(agent, lookups: [firstToken])
    }

    func testAMessageTheServerWillNotShowIsUnknown() async throws {
        let agent = try await lookUp { _ in (404, ["error": ["code": "message_not_found"]]) }
        assertUnknown(agent, lookups: [firstToken])
    }

    func testAServerFailureIsUnknownAfterOneLookup() async throws {
        let agent = try await lookUp { _ in (503, ["error": ["code": "unavailable"]]) }
        assertUnknown(agent, lookups: [firstToken])
    }

    func testOfflineIsUnknownAfterOneLookup() async throws {
        let agent = try await lookUp { _ in nil }
        assertUnknown(agent, lookups: [firstToken])
    }

    func testARefusalIsRetriedOnceAsTheSamePersonOnly() async throws {
        for status in [401, 403] {
            net.credentials = [credential(token: firstToken), credential(token: "at_live_receipts_same")]
            let agent = try await lookUp { _ in (status, ["error": ["code": "unauthorized"]]) }
            assertUnknown(agent, lookups: [firstToken, "at_live_receipts_same"])
            try await tearDown()
            try await setUp()
        }
    }

    func testASamePersonRefreshRetriesOnceAndIsApplied() async throws {
        let second = "at_live_receipts_same"
        net.credentials = [credential(token: firstToken), credential(token: second)]
        let row = acceptedRow(message: "m_mine")
        let agent = try await lookUp { token in
            token == second ? (200, ["ok": true, "data": row]) : (401, [:])
        }
        XCTAssertEqual(lookups.map(\.token), [firstToken, second], "one logical lookup and one same-person retry")
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
    }

    func testARefreshToAnotherPersonIsNotRetriedUnderIt() async throws {
        let other = "at_live_receipts_other"
        net.credentials = [credential(token: firstToken), credential(token: other, agentID: "agent-receipt-other-person")]
        let row = acceptedRow(message: "m_mine")
        let agent = try await lookUp { token in
            token == other ? (200, ["ok": true, "data": row]) : (401, [:])
        }
        assertUnknown(agent, lookups: [firstToken])
        // The other person's credential is not stored: the row is still the
        // first person's, under the first token.
        XCTAssertEqual(readSecure("agentToken"), firstToken)
        XCTAssertEqual(client.outgoingReceiptBinding(for: agent)?.author.personID, ReceiptNetwork.personID)
    }

    // MARK: The stored person ID follows the token

    func testATokenSaveFailureOnRefreshKeepsThePreviousAgentID() async throws {
        net.credentials = [credential(token: firstToken),
                           credential(token: "at_live_receipts_other", agentID: "agent-receipt-other-person")]
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        net.deliveries = { _ in (401, ["error": ["code": "unauthorized"]]) }
        await signIn()
        RelayClient.failNextSecureWrite(of: "agentToken")
        let agent = try await openConversation()
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID,
                       "the new credential's ID is not stored beside a token that was not saved")
        XCTAssertEqual(lookups.map(\.token), [firstToken], "nothing is asked under the other credential")
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    func testASignInWhoseIDSaveFailsRestoresThePreviousPair() async throws {
        net.credentials = [credential(token: firstToken),
                           credential(token: "at_live_receipts_other", agentID: "agent-receipt-other-person")]
        await signIn()
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
        // A saved Cloud sign-in finishing again, as for an older identity.
        UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
        RelayClient.failNextSecureWrite(of: "messagingAgentID")
        await client.resumePendingSignIn()
        XCTAssertEqual(readSecure("agentToken"), firstToken, "the token and its ID change together or not at all")
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
    }

    // MARK: An ID save that fails while the old ID survives

    func testAnIDSaveFailingWithTheOldIDSurvivingOnRefreshKeepsNoPair() async throws {
        let other = "at_live_receipts_other"
        net.credentials = [credential(token: firstToken), credential(token: other, agentID: "agent-receipt-other-person")]
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        net.deliveries = { _ in (401, ["error": ["code": "unauthorized"]]) }
        await signIn()
        RelayClient.failNextSecureWrite(of: "messagingAgentID", keepingOld: true)
        let agent = try await openConversation()
        // Another person's credential is rejected before anything is saved,
        // so the first person's token and ID stay together.
        XCTAssertEqual(readSecure("agentToken"), firstToken)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
        XCTAssertTrue(net.seen.allSatisfy { $0.token != other })
        XCTAssertEqual(lookups.map(\.token), [firstToken])
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    func testAnIDSaveFailingWithTheOldIDSurvivingOnSignInRestoresThePreviousPair() async throws {
        net.credentials = [credential(token: firstToken),
                           credential(token: "at_live_receipts_other", agentID: "agent-receipt-other-person")]
        await signIn()
        UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
        RelayClient.failNextSecureWrite(of: "messagingAgentID", keepingOld: true)
        await client.resumePendingSignIn()
        XCTAssertEqual(readSecure("agentToken"), firstToken)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
    }

    // MARK: A token saved while its ID is not

    /// A conversation-list read meets a refusal; the refresh saves the other
    /// person's token, and the ID save fails (`keepingOld`: the old ID survives).
    private func refreshWithFailedIDSave(keepingOld: Bool) async throws {
        let other = "at_live_receipts_other"
        // The same person with a new token and a new name.
        var renamed = credential(token: other)
        renamed["name"] = "unit-receipt-renamed"
        net.credentials = [credential(token: firstToken), renamed]
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let accepted = acceptedRow(message: "m_mine")
        net.deliveries = { _ in (200, ["ok": true, "data": accepted]) }
        await signIn()
        let agent = try await openConversation()
        XCTAssertEqual(lookups.count, 1)
        await client.registerPushToken("unit-push-token")
        let pushRegistrations = { self.net.seen.filter { $0.method == "PUT" && $0.path == "/mobile/push-device" }.count }
        XCTAssertEqual(pushRegistrations(), 1)

        net.refuseConversationsFor = firstToken
        RelayClient.failNextSecureWrite(of: "messagingAgentID", keepingOld: keepingOld)
        await client.refresh()

        // The token change took effect as it did before IDs were stored.
        XCTAssertEqual(readSecure("agentToken"), other)
        XCTAssertTrue(net.seen.contains { $0.path == "/dm/conversations" && $0.token == other },
                      "the refused request was sent again with the new token")
        XCTAssertEqual(UserDefaults.standard.string(forKey: "relay.mobileName"), "unit-receipt-renamed")
        await client.registerPushToken("unit-push-token")
        XCTAssertEqual(pushRegistrations(), 2, "push registration starts over for the new token")
        if keepingOld {
            // The surviving ID is this same person's: the pair is right.
            XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
        } else {
            // No ID beside the new token, so no receipt lookup.
            XCTAssertNil(readSecure("messagingAgentID"))
            XCTAssertNil(client.outgoingReceiptBinding(for: agent))
            _ = await client.refreshDelivery(for: agent)
            XCTAssertEqual(lookups.count, 1, "no lookup without proof")
        }
    }

    func testATokenSavedWhileItsIDIsNotStillTakesEffect() async throws {
        try await refreshWithFailedIDSave(keepingOld: false)
    }

    func testATokenSavedWhileTheOldIDSurvivesStillTakesEffect() async throws {
        try await refreshWithFailedIDSave(keepingOld: true)
    }

    // MARK: Stale answers

    private func heldLookup(meanwhile change: () async -> Void) async throws -> RelayAgent {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let row = acceptedRow(message: "m_mine")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        net.holdDeliveries = true
        await signIn()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        client.selectConversation(agent)
        let load = Task { await client.loadHistory(for: agent) }
        await waitUntil { self.net.heldCount > 0 }
        XCTAssertEqual(net.heldCount, 1)
        await change()
        net.release()
        await load.value
        XCTAssertTrue(client.outgoingReceipts.isEmpty, "nothing applied")
        return agent
    }

    func testAnAnswerAfterAnIdentitySwitchIsDropped() async throws {
        let agent = try await heldLookup { client.advanceSessionGeneration() }
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    func testAnAnswerAfterAWorkspaceSwitchIsDropped() async throws {
        _ = try await heldLookup { client.cloudWorkspaceID = "2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e" }
    }

    func testAnAnswerAfterAnotherChatOpenedIsDropped() async throws {
        _ = try await heldLookup { client.selectConversation(nil) }
    }

    func testAnAnswerAfterAnotherPersonSignedInIsDropped() async throws {
        var other = credential(token: "at_live_receipts_other", agentID: "agent-receipt-other-person")
        other["name"] = "unit-receipt-other-name"
        net.credentials = [credential(token: firstToken), other]
        let agent = try await heldLookup {
            // A saved Cloud sign-in finishes as another person meanwhile.
            UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
            await client.resumePendingSignIn()
        }
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    // MARK: Overlapping and fresh lookups

    private func ok(_ data: [String: Any]) -> (Int, Any)? { (200, ["ok": true, "data": data]) }

    /// The person's row to an agent, opened with `first` as its answer.
    private func openAgentRow(first: [String: Any]) async throws -> RelayAgent {
        net.peerType = "agent"
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let answer = ok(first)
        net.deliveries = { _ in answer }
        await signIn()
        return try await openConversation()
    }

    /// Two lookups for the same row in flight; the newer is answered first,
    /// then the older one. Returns the label after each.
    private func overlapping(newer: (Int, Any)?, older: (Int, Any)?) async throws -> (String, String) {
        let agent = try await openAgentRow(first: rows([("d_mine", false)], message: "m_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
        net.holdDeliveries = true
        let first = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        let second = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 2 }
        XCTAssertEqual(net.heldCount, 2)
        net.deliveries = { _ in newer }
        net.releaseNewest()
        _ = await second.value
        let afterNewer = client.deliveryWord(to: agent)
        net.deliveries = { _ in older }
        net.releaseOldest()
        _ = await first.value
        return (afterNewer, client.deliveryWord(to: agent))
    }

    func testAnOlderAcceptedAnswerArrivingLastDoesNotUndoRead() async throws {
        let (afterNewer, afterOlder) = try await overlapping(newer: ok(consumeAnswer(delivery: "d_mine")),
                                                             older: ok(acceptedRow(message: "m_mine", delivery: "d_mine")))
        XCTAssertEqual(afterNewer, "Read")
        XCTAssertEqual(afterOlder, "Read")
    }

    func testAnOlderReadAnswerArrivingLastDoesNotReplaceAccepted() async throws {
        let (afterNewer, afterOlder) = try await overlapping(newer: ok(acceptedRow(message: "m_mine", delivery: "d_mine")),
                                                             older: ok(consumeAnswer(delivery: "d_mine")))
        XCTAssertEqual(afterNewer, "Delivered")
        XCTAssertEqual(afterOlder, "Delivered")
    }

    func testAnOlderAcceptedAnswerArrivingLastDoesNotReplaceNotAccepted() async throws {
        let (afterNewer, afterOlder) = try await overlapping(newer: ok(rows([("d_mine", false)], message: "m_mine")),
                                                             older: ok(acceptedRow(message: "m_mine", delivery: "d_mine")))
        XCTAssertEqual(afterNewer, "Sent")
        XCTAssertEqual(afterOlder, "Sent")
    }

    func testAFailedLookupAfterReadLeavesRead() async throws {
        let (afterNewer, afterOlder) = try await overlapping(newer: ok(consumeAnswer(delivery: "d_mine")),
                                                             older: (503, ["error": ["code": "unavailable"]]))
        XCTAssertEqual(afterNewer, "Read")
        XCTAssertEqual(afterOlder, "Read")
    }

    func testAFreshAnswerWithoutAcceptedAtWithdrawsAccepted() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        let queued = ok(rows([("d_mine", false)], message: "m_mine"))
        net.deliveries = { _ in queued }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    func testAFreshAnswerWithRedactedConsumeIsAcceptedNotRead() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        var redacted = consumeAnswer(delivery: "d_mine")
        var entries = redacted["deliveries"] as! [[String: Any]]
        entries[0]["explicit_consume"] = NSNull()
        redacted["deliveries"] = entries
        let answer = ok(redacted)
        net.deliveries = { _ in answer }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
    }

    func testAFreshAnswerWithoutThePinnedRowShowsTheSendStateAndKeepsThePin() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        let other = ok(acceptedRow(message: "m_mine", delivery: "d_other"))
        net.deliveries = { _ in other }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent", "the other row never takes over")
        let back = ok(acceptedRow(message: "m_mine", delivery: "d_mine"))
        net.deliveries = { _ in back }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
    }

    // MARK: A history load rechecks a final receipt once

    private func redactedConsume() -> (Int, Any)? {
        var redacted = consumeAnswer(delivery: "d_mine")
        var entries = redacted["deliveries"] as! [[String: Any]]
        entries[0]["explicit_consume"] = NSNull()
        redacted["deliveries"] = entries
        return ok(redacted)
    }

    private func reopen() async throws -> RelayAgent {
        client.selectConversation(nil)
        return try await openConversation()
    }

    func testReopeningRechecksReadAndARedactedConsumeShowsAccepted() async throws {
        var agent = try await openAgentRow(first: consumeAnswer(delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
        let answer = redactedConsume()
        net.deliveries = { _ in answer }
        agent = try await reopen()
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        XCTAssertEqual(lookups.count, 2)
    }

    func testReopeningRechecksAPersonsAcceptedAndNoAcceptedAtShowsSent() async throws {
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let accepted = ok(acceptedRow(message: "m_mine", delivery: "d_mine"))
        net.deliveries = { _ in accepted }
        await signIn()
        var agent = try await openConversation()
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        let queued = ok(rows([("d_mine", false)], message: "m_mine"))
        net.deliveries = { _ in queued }
        agent = try await reopen()
        XCTAssertEqual(client.deliveryWord(to: agent), "Sent")
    }

    func testOpeningRechecksAFinalRowOnceAndPeriodicLoadsDoNot() async throws {
        var agent = try await openAgentRow(first: consumeAnswer(delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
        XCTAssertEqual(lookups.count, 1)
        agent = try await reopen()
        XCTAssertEqual(lookups.count, 2, "opening the conversation rechecks the final row once")
        await client.loadHistory(for: agent)
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2, "periodic reloads of the open conversation ask nothing")
        // The post-send poll's call stops at the final receipt.
        let settled = await client.refreshDelivery(for: agent)
        XCTAssertTrue(settled)
        XCTAssertEqual(lookups.count, 2, "no lookup from the poll after a final state")
        // Leaving for another conversation and coming back opens it again.
        client.selectConversation(RelayAgent(conversation: ["participants": [["agent_name": "unit-receipt-elsewhere"]]]))
        agent = try await openConversation()
        XCTAssertEqual(lookups.count, 3)
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
    }

    func testAnOlderLookupArrivingAfterTheReopenLookupIsDropped() async throws {
        let agent = try await openAgentRow(first: consumeAnswer(delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
        net.holdDeliveries = true
        // An opening whose lookup is held, then another opening (newer).
        client.selectConversation(nil)
        client.selectConversation(agent)
        let older = Task { await client.loadHistory(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        client.selectConversation(nil)
        client.selectConversation(agent)
        let newer = Task { await client.loadHistory(for: agent) }
        await waitUntil { self.net.heldCount == 2 }
        XCTAssertEqual(net.heldCount, 2)
        let redacted = redactedConsume()
        net.deliveries = { _ in redacted }
        net.releaseNewest()
        await newer.value
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        let read = ok(consumeAnswer(delivery: "d_mine"))
        net.deliveries = { _ in read }
        net.releaseOldest()
        await older.value
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered", "the older answer arriving last is dropped")
    }

    // MARK: The recheck mark belongs to one opening

    /// An agent row whose receipt is final (Read), opened once.
    private func finalRow() async throws -> RelayAgent {
        let agent = try await openAgentRow(first: consumeAnswer(delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Read")
        XCTAssertEqual(lookups.count, 1)
        return agent
    }

    func testAFirstLoadThatFailsLeavesTheRecheckForTheNextReload() async throws {
        var agent = try await finalRow()
        net.historyFails = true
        agent = try await reopen()
        XCTAssertEqual(lookups.count, 1, "no lookup without history")
        net.historyFails = false
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2, "the next reload of the same opening rechecks once")
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2)
    }

    func testAFirstLoadWithoutABindingLeavesTheRecheckForTheNextReload() async throws {
        var agent = try await finalRow()
        net.participantIDs = false
        await client.refresh()
        agent = try await reopen()
        XCTAssertNil(client.outgoingReceiptBinding(for: agent))
        XCTAssertEqual(lookups.count, 1)
        net.participantIDs = true
        await client.refresh()
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2)
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2)
    }

    func testAFailedRecheckSpendsTheOpening() async throws {
        var agent = try await finalRow()
        net.deliveries = { _ in (503, ["error": ["code": "unavailable"]]) }
        agent = try await reopen()
        XCTAssertEqual(lookups.count, 2, "the recheck was issued")
        XCTAssertEqual(client.deliveryWord(to: agent), "Read", "and failed: nothing changes")
        await client.loadHistory(for: agent)
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2, "no second try in the same opening")
        agent = try await reopen()
        XCTAssertEqual(lookups.count, 3, "the next opening rechecks")
    }

    func testALoadFromAnEarlierOpeningNeitherUsesNorSpendsTheMark() async throws {
        let agent = try await finalRow()
        // Opening 1: its history read is held.
        client.selectConversation(nil)
        client.selectConversation(agent)
        net.holdHistory = true
        let stale = Task { await client.loadHistory(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        XCTAssertEqual(net.heldCount, 1)
        // The person leaves and opens the same chat again: opening 2.
        client.selectConversation(nil)
        client.selectConversation(agent)
        net.holdHistory = false
        // Opening 1's load resumes now: it loads history but asks nothing.
        net.release()
        await stale.value
        XCTAssertEqual(lookups.count, 1, "a load from an earlier opening rechecks nothing")
        // Opening 2's first load still has its one recheck.
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2)
        await client.loadHistory(for: agent)
        XCTAssertEqual(lookups.count, 2, "exactly one for opening 2")
    }

    // MARK: Lookup bookkeeping

    func testTheNewestLookupLeavesNoBookkeeping() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        XCTAssertEqual(client.receiptLookupsInFlight, 0)
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(client.receiptLookupsInFlight, 0)
        _ = await overlappingAgain(agent, newer: ok(consumeAnswer(delivery: "d_mine")),
                                   older: ok(acceptedRow(message: "m_mine", delivery: "d_mine")))
        XCTAssertEqual(client.deliveryWord(to: agent), "Read", "the older answer arriving last is dropped")
        XCTAssertEqual(client.receiptLookupsInFlight, 0)
    }

    /// Two lookups held for an open row; `newer` answers first, then `older`.
    private func overlappingAgain(_ agent: RelayAgent, newer: (Int, Any)?, older: (Int, Any)?) async -> (String, String) {
        net.holdDeliveries = true
        let first = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        let second = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 2 }
        net.deliveries = { _ in newer }
        net.releaseNewest()
        _ = await second.value
        let afterNewer = client.deliveryWord(to: agent)
        net.deliveries = { _ in older }
        net.releaseOldest()
        _ = await first.value
        net.holdDeliveries = false
        return (afterNewer, client.deliveryWord(to: agent))
    }

    func testAnOlderLookupFailingKeepsTheNewerOnesEntry() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        net.holdDeliveries = true
        let older = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        let newer = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 2 }
        net.deliveries = { _ in (503, ["error": ["code": "unavailable"]]) }
        net.releaseOldest()
        _ = await older.value
        XCTAssertEqual(client.receiptLookupsInFlight, 1, "the newer lookup's entry is still held")
        let read = ok(consumeAnswer(delivery: "d_mine"))
        net.deliveries = { _ in read }
        net.releaseNewest()
        _ = await newer.value
        XCTAssertEqual(client.deliveryWord(to: agent), "Read", "the newer answer still applies")
        XCTAssertEqual(client.receiptLookupsInFlight, 0)
    }

    func testALookupInFlightAcrossSignOutAppliesNothingAndLeavesNothing() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        net.holdDeliveries = true
        let lookup = Task { await client.refreshDelivery(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        XCTAssertEqual(client.receiptLookupsInFlight, 1)
        await client.signOut()
        XCTAssertEqual(client.receiptLookupsInFlight, 0, "cleared with the receipts")
        let read = ok(consumeAnswer(delivery: "d_mine"))
        net.deliveries = { _ in read }
        net.release()
        _ = await lookup.value
        XCTAssertTrue(client.outgoingReceipts.isEmpty)
        XCTAssertEqual(client.receiptLookupsInFlight, 0)
    }

    // MARK: An unrecognised state on the pinned row

    func testAPinnedRowWithNoStateKeepsAccepted() async throws {
        let agent = try await openAgentRow(first: acceptedRow(message: "m_mine", delivery: "d_mine"))
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        var stateless = acceptedRow(message: "m_mine", delivery: "d_mine")
        var entries = stateless["deliveries"] as! [[String: Any]]
        entries[0]["state"] = nil
        stateless["deliveries"] = entries
        let answer = ok(stateless)
        net.deliveries = { _ in answer }
        _ = await client.refreshDelivery(for: agent)
        XCTAssertEqual(lookups.count, 2)
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
    }

    // MARK: A refused request is never replayed as another person

    private let otherToken = "at_live_receipts_other"
    private func otherPerson() -> [String: Any] {
        var other = credential(token: otherToken, agentID: "agent-receipt-other-person")
        other["name"] = "unit-receipt-other-name"
        return other
    }
    private var underOther: [ReceiptNetwork.Seen] { net.seen.filter { $0.token == otherToken } }
    private var trace: String { net.seen.map { "\($0.method) \($0.path) \($0.token)" }.joined(separator: "\n") }

    /// Nothing of the first person's sign-in changed.
    private func assertFirstPersonKept(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(readSecure("agentToken"), firstToken, "stored token", file: file, line: line)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID, "stored agent ID", file: file, line: line)
        XCTAssertEqual(UserDefaults.standard.string(forKey: "relay.mobileName"), ReceiptNetwork.me, "stored name", file: file, line: line)
        XCTAssertTrue(underOther.isEmpty, "requests under the other person's token:\n\(trace)", file: file, line: line)
    }

    func testARefusedReadIsNotReplayedAsAnotherPerson() async throws {
        net.credentials = [credential(token: firstToken), otherPerson()]
        await signIn()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        let first = firstToken
        net.refuse = { method, path, token in token == first && path.hasPrefix("/dm/") && method == "GET" }
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        assertFirstPersonKept()
    }

    func testARefusedSendIsNotReplayedAsAnotherPerson() async throws {
        net.credentials = [credential(token: firstToken), otherPerson()]
        net.sendAnswer = ["message": ["id": "m_sent", "agent_id": "agent-receipt-other-person"]]
        await signIn()
        let agent = try await openConversation()
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "POST" && path == "/dm" }
        let outcome = await client.send("Invented text", attachments: [], to: agent)
        XCTAssertEqual(outcome, .failed, "the send is not applied as another person")
        assertFirstPersonKept()
    }

    func testARefusedReadReceiptIsNotReplayedAsAnotherPerson() async throws {
        net.credentials = [credential(token: firstToken), otherPerson()]
        net.unreadPeerMessage = true
        await signIn()
        client.isAppActive = { true }
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "POST" && path.hasSuffix("/read") }
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        XCTAssertTrue(net.seen.contains { $0.method == "POST" && $0.path == "/messages/m_peer/read" && $0.token == first },
                      "the read receipt was tried as the person:\n\(trace)")
        assertFirstPersonKept()
    }

    /// A refused read whose credential refresh is held while `change` runs.
    private func refreshHeld(during change: () async -> Void) async throws {
        net.credentials = [credential(token: firstToken), credential(token: otherToken)]
        await signIn()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        let first = firstToken
        net.refuse = { method, path, token in token == first && path.hasPrefix("/dm/") && method == "GET" }
        net.holdCredentials = true
        client.selectConversation(agent)
        let load = Task { await client.loadHistory(for: agent) }
        await waitUntil { self.net.heldCount == 1 }
        XCTAssertEqual(net.heldCount, 1, "the credential refresh is in flight")
        await change()
        net.release()
        await load.value
    }

    func testARefreshCompletingAfterAnIdentitySwitchStoresAndReplaysNothing() async throws {
        try await refreshHeld { client.advanceSessionGeneration() }
        XCTAssertEqual(readSecure("agentToken"), firstToken)
        XCTAssertTrue(underOther.isEmpty, "replayed after the switch:\n\(trace)")
    }

    func testARefreshCompletingAfterAWorkspaceSwitchStoresAndReplaysNothing() async throws {
        try await refreshHeld { client.cloudWorkspaceID = "2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e" }
        XCTAssertEqual(readSecure("agentToken"), firstToken)
        XCTAssertTrue(underOther.isEmpty, "replayed after the switch:\n\(trace)")
    }

    func testACredentialForAnotherServerIsRejected() async throws {
        var elsewhere = credential(token: otherToken)
        elsewhere["relaycastUrl"] = "https://another-relay.example"
        net.credentials = [credential(token: firstToken), elsewhere]
        net.sendAnswer = ["message": ["id": "m_sent"]]
        await signIn()
        let agent = try await openConversation()
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "POST" && path == "/dm" }
        let outcome = await client.send("Invented text", attachments: [], to: agent)
        XCTAssertEqual(outcome, .failed)
        XCTAssertEqual(credentialRequests, 2, "the credential was refreshed and then rejected")
        XCTAssertEqual(net.seen.filter { $0.method == "POST" && $0.path == "/dm" }.map(\.token), [firstToken], "no retry")
        XCTAssertEqual(client.error, UserFacingError.signIn, "the refusal asks the person to sign in again")
        assertFirstPersonKept()
    }

    // MARK: Accepted and rejected refreshes

    private func pushRegistrations() -> Int {
        net.seen.filter { $0.method == "PUT" && $0.path == "/mobile/push-device" }.count
    }

    func testASamePersonRefreshRetriesOnceAndUpdatesTheCredential() async throws {
        var renamed = credential(token: otherToken)
        renamed["name"] = "unit-receipt-renamed"
        net.credentials = [credential(token: firstToken), renamed]
        await signIn()
        await client.registerPushToken("unit-push-token")
        XCTAssertEqual(pushRegistrations(), 1)
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        let first = firstToken
        net.refuse = { method, path, token in token == first && path.hasPrefix("/dm/") && method == "GET" }
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        let historyReads = net.seen.filter { $0.path == "/dm/\(ReceiptNetwork.thread)/messages" }.map(\.token)
        XCTAssertEqual(historyReads, [firstToken, otherToken], "one retry, as the same person")
        XCTAssertEqual(readSecure("agentToken"), otherToken)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
        XCTAssertEqual(UserDefaults.standard.string(forKey: "relay.mobileName"), "unit-receipt-renamed")
        await client.registerPushToken("unit-push-token")
        XCTAssertEqual(pushRegistrations(), 2, "push registration starts over")
    }

    func testARejectedRefreshLeavesEverythingAsItWas() async throws {
        net.credentials = [credential(token: firstToken), otherPerson()]
        net.history.insert(message("m_mine", from: ReceiptNetwork.me, id: ReceiptNetwork.personID), at: 0)
        let row = acceptedRow(message: "m_mine")
        net.deliveries = { _ in (200, ["ok": true, "data": row]) }
        await signIn()
        await client.registerPushToken("unit-push-token")
        let agent = try await openConversation()
        let conversations = client.conversations.map(\.id)
        let messages = client.messages.map(\.id)
        let unread = client.unreadConversationIDs
        let receipts = client.outgoingReceipts
        let session = client.sessionGeneration
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")

        let first = firstToken
        net.refuse = { _, _, token in token == first }
        await client.loadHistory(for: agent)
        await client.refresh()

        assertFirstPersonKept()
        XCTAssertEqual(client.conversations.map(\.id), conversations)
        XCTAssertEqual(client.messages.map(\.id), messages)
        XCTAssertEqual(client.unreadConversationIDs, unread)
        XCTAssertEqual(client.outgoingReceipts, receipts)
        XCTAssertEqual(client.sessionGeneration, session)
        XCTAssertEqual(client.deliveryWord(to: agent), "Delivered")
        await client.registerPushToken("unit-push-token")
        XCTAssertEqual(pushRegistrations(), 1, "push registration kept for the first person")
    }

    func testConcurrentRefusedRequestsShareOneRefresh() async throws {
        net.credentials = [credential(token: firstToken), credential(token: otherToken)]
        await signIn()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        client.selectConversation(agent)
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "GET" && (path.hasPrefix("/dm/") || path == "/inbox") }
        net.holdCredentials = true
        let credentialRequests = { self.net.seen.filter { $0.path.hasSuffix("/messaging/identity/credential") }.count }
        XCTAssertEqual(credentialRequests(), 1, "the sign-in's")
        let loads = Task {
            async let a: Void = client.loadHistory(for: agent)
            async let b: Void = client.pollMessages()
            async let c: Void = client.loadHistory(for: agent)
            _ = await (a, b, c)
        }
        await waitUntil { self.net.heldCount == 1 && self.net.seen.filter { $0.token == first && ($0.path.hasPrefix("/dm/") || $0.path == "/inbox") }.count >= 3 }
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(credentialRequests(), 2, "one refresh in flight for the refused requests")
        net.release()
        await loads.value
        XCTAssertEqual(credentialRequests(), 2)
        XCTAssertEqual(readSecure("agentToken"), otherToken)
    }

    func testRequestsSharingARefreshWhoseIDSaveFailsAreAllSentAgain() async throws {
        net.credentials = [credential(token: firstToken), credential(token: otherToken)]
        await signIn()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        client.selectConversation(agent)
        let first = firstToken
        let historyPath = "/dm/\(ReceiptNetwork.thread)/messages"
        net.refuse = { method, path, token in token == first && method == "GET" && path == historyPath }
        net.holdCredentials = true
        RelayClient.failNextSecureWrite(of: "messagingAgentID")
        let historyReads = { self.net.seen.filter { $0.path == historyPath }.map(\.token) }
        let loads = Task {
            async let a: Void = client.loadHistory(for: agent)
            async let b: Void = client.loadHistory(for: agent)
            _ = await (a, b)
        }
        await waitUntil { self.net.heldCount == 1 && historyReads().count >= 2 }
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(credentialRequests, 2, "one refresh in flight for both refused reads")
        net.release()
        await loads.value
        XCTAssertEqual(credentialRequests, 2, "the sign-in's and the one shared refresh")
        XCTAssertEqual(historyReads(), [firstToken, firstToken, otherToken, otherToken],
                       "both reads sent again once, with the new token:\n\(trace)")
        XCTAssertEqual(readSecure("agentToken"), otherToken)
        XCTAssertNil(readSecure("messagingAgentID"), "no ID beside the new token")
    }

    // MARK: A token saved before agent IDs were kept

    /// Paired as an older build left it: a token with no agent ID.
    private func olderInstall() async throws -> RelayAgent {
        writeSecure(ReceiptNetwork.workspaceKey, for: "workspaceKey")
        writeSecure(firstToken, for: "agentToken")
        writeSecure(ReceiptNetwork.relaycast, for: "relaycastURL")
        writeSecure("refresh-receipts", for: "cloudRefreshToken")
        writeSecure("access-receipts", for: "cloudAccessToken")
        writeSecure(ISO8601DateFormatter().string(from: Date().addingTimeInterval(3_600)), for: "cloudAccessExpiresAt")
        UserDefaults.standard.set("cloud", forKey: "relay.messagingIdentitySource")
        UserDefaults.standard.set(ReceiptNetwork.workspaceID, forKey: "relay.workspaceID")
        UserDefaults.standard.set(ReceiptNetwork.me, forKey: "relay.mobileName")
        client = RelayClient()
        client.isAppActive = { false }
        client.notificationCenter = RelayNotificationCenter(delivered: { [] }, remove: { _ in }, post: { _ in })
        await client.refresh()
        return try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
    }

    private var credentialRequests: Int { net.seen.filter { $0.path.hasSuffix("/messaging/identity/credential") }.count }

    /// Nothing of the older install's pairing changed, and nothing was asked of Cloud.
    private func assertLegacyKept(file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(credentialRequests, 0, "no credential fetched", file: file, line: line)
        XCTAssertEqual(readSecure("agentToken"), firstToken, "stored token", file: file, line: line)
        XCTAssertNil(readSecure("messagingAgentID"), "still no agent ID", file: file, line: line)
        XCTAssertEqual(UserDefaults.standard.string(forKey: "relay.mobileName"), ReceiptNetwork.me, "stored name", file: file, line: line)
        XCTAssertTrue(underOther.isEmpty, "requests under another token:\n\(trace)", file: file, line: line)
    }

    func testALegacyInstallWithARefusedReadIsAskedToSignInAgain() async throws {
        // Cloud would answer with the same name; it is never asked.
        net.credentials = [credential(token: otherToken)]
        let agent = try await olderInstall()
        let first = firstToken
        net.refuse = { method, path, token in token == first && path.hasPrefix("/dm/") && method == "GET" }
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        let historyReads = net.seen.filter { $0.path == "/dm/\(ReceiptNetwork.thread)/messages" }.map(\.token)
        XCTAssertEqual(historyReads, [firstToken], "no retry")
        assertLegacyKept()
        XCTAssertEqual(client.refreshNotice, UserFacingError.staleMessages, "the refused read shows as it did for any refusal")
    }

    func testALegacyInstallWithARefusedSendIsAskedToSignInAgain() async throws {
        net.credentials = [credential(token: otherToken)]
        net.sendAnswer = ["message": ["id": "m_sent"]]
        let agent = try await olderInstall()
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "POST" && path == "/dm" }
        let outcome = await client.send("Invented text", attachments: [], to: agent)
        XCTAssertEqual(outcome, .failed)
        XCTAssertEqual(net.seen.filter { $0.method == "POST" && $0.path == "/dm" }.map(\.token), [firstToken], "no retry")
        XCTAssertEqual(client.error, UserFacingError.signIn)
        assertLegacyKept()
    }

    func testALegacyInstallWithARefusedReadReceiptIsNotResent() async throws {
        net.credentials = [credential(token: otherToken)]
        net.unreadPeerMessage = true
        let agent = try await olderInstall()
        client.isAppActive = { true }
        let first = firstToken
        net.refuse = { method, path, token in token == first && method == "POST" && path.hasSuffix("/read") }
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        XCTAssertEqual(net.seen.filter { $0.method == "POST" && $0.path == "/messages/m_peer/read" }.map(\.token), [firstToken],
                       "tried once, as the person, and not again:\n\(trace)")
        assertLegacyKept()
    }

    func testALegacyInstallKeepsWorkingWhileItsRequestsSucceed() async throws {
        net.credentials = [credential(token: otherToken)]
        net.sendAnswer = ["message": ["id": "m_sent"]]
        let agent = try await olderInstall()
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        let outcome = await client.send("Invented text", attachments: [], to: agent)
        XCTAssertEqual(outcome, .accepted(messageID: "m_sent"))
        let relaycast = net.seen.filter { !$0.path.hasPrefix("/cloud/") }
        XCTAssertTrue(relaycast.allSatisfy { $0.token == firstToken || $0.token == ReceiptNetwork.workspaceKey },
                      "only the stored credentials:\n\(trace)")
        assertLegacyKept()
    }

    func testAFreshSignInGivesTheAgentIDAndThenARefusalIsRetriedOnce() async throws {
        let signedIn = "at_live_receipts_signed_in"
        net.credentials = [credential(token: signedIn), credential(token: otherToken)]
        _ = try await olderInstall()
        XCTAssertNil(readSecure("messagingAgentID"))
        // An explicit sign-in, finished the way the app finishes one.
        UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
        await client.resumePendingSignIn()
        XCTAssertEqual(readSecure("agentToken"), signedIn)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
        let agent = try XCTUnwrap(client.conversations.first { $0.name == ReceiptNetwork.peer })
        net.refuse = { method, path, token in token == signedIn && path.hasPrefix("/dm/") && method == "GET" }
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        let historyReads = net.seen.filter { $0.path == "/dm/\(ReceiptNetwork.thread)/messages" }.map(\.token)
        XCTAssertEqual(historyReads, [signedIn, otherToken], "exactly one retry as the same person")
        XCTAssertEqual(readSecure("agentToken"), otherToken)
        XCTAssertEqual(readSecure("messagingAgentID"), ReceiptNetwork.personID)
    }

    // Thread reads preserve the source surface's credential at the HTTP boundary.
    private func threadRow(_ id: String, root: String? = nil) -> JSONObject {
        var row = message(id, from: ReceiptNetwork.peer, id: ReceiptNetwork.peerID)
        if let root { row["thread_id"] = root }
        return row
    }

    private var threadRequests: [ReceiptNetwork.Seen] {
        net.seen.filter { $0.path.hasSuffix("/replies") }
    }

    func testOwnDMThreadReadUsesPersonCredential() async throws {
        await signIn()
        net.threadPages["own-root"] = ["parent": threadRow("own-root"),
                                       "replies": [threadRow("own-reply", root: "own-root")]]
        let presentation = MessageThreadPresentation(messageID: "own-root",
            agent: RelayAgent(relay: ["name": ReceiptNetwork.peer]), canReply: true)
        let thread = try await client.loadMessageThread(presentation.messageID, readContext: presentation.readContext)
        XCTAssertEqual(thread.replies.map(\.id), ["own-reply"])
        XCTAssertEqual(threadRequests, [.init(method: "GET", path: "/messages/own-root/replies", token: firstToken)])
    }

    func testSharedLogThreadKeepsWorkspaceCredentialAcrossCanonicalRootAndPagination() async throws {
        await signIn()
        net.outsiderThreadIDs = ["foreign-reply", "foreign-root"]
        net.threadPages["foreign-reply"] = ["parent": threadRow("foreign-reply", root: "foreign-root"), "replies": []]
        net.threadPages["foreign-root"] = ["parent": threadRow("foreign-root"),
            "replies": (1...100).map { threadRow(String($0), root: "foreign-root") }]
        net.threadPages["foreign-root|after=100"] = ["parent": threadRow("foreign-root"),
            "replies": [threadRow("101", root: "foreign-root")]]
        let presentation = MessageThreadPresentation(messageID: "foreign-reply",
            agent: RelayAgent(relay: ["name": ReceiptNetwork.peer]), canReply: false, readContext: .sharedLog)
        let thread = try await client.loadMessageThread(presentation.messageID, readContext: presentation.readContext)
        XCTAssertFalse(presentation.canReply)
        XCTAssertEqual(thread.parent.id, "foreign-root")
        XCTAssertEqual(thread.replies.count, 101)
        XCTAssertEqual(threadRequests.map(\.path), ["/messages/foreign-reply/replies", "/messages/foreign-root/replies", "/messages/foreign-root/replies"])
        XCTAssertEqual(threadRequests.map(\.token), Array(repeating: ReceiptNetwork.workspaceKey, count: 3))
    }

    func testOutsiderThreadReadRefusesPersonCredentialWithoutWorkspaceFallbackOrCachedAccess() async throws {
        await signIn()
        net.outsiderThreadIDs = ["foreign-root"]
        net.threadPages["foreign-root"] = ["parent": threadRow("foreign-root"), "replies": []]
        _ = try await client.loadMessageThread("foreign-root", readContext: .sharedLog)
        XCTAssertNotNil(client.messageThreads["foreign-root"])
        do {
            _ = try await client.loadMessageThread("foreign-root")
            XCTFail("A cached workspace read must not authorize an outsider person read")
        } catch let error as RelayAPIError {
            XCTAssertEqual(error.status, 404)
            XCTAssertEqual(error.code, "message_not_found")
        }
        XCTAssertEqual(threadRequests.map(\.token), [ReceiptNetwork.workspaceKey, firstToken])
        XCTAssertTrue(threadRequests.allSatisfy { $0.method == "GET" })
    }

    func testThreadPostAfterSharedLogReadStillUsesPersonCredential() async throws {
        await signIn()
        net.threadPages["own-root"] = ["parent": threadRow("own-root"), "replies": []]
        _ = try await client.loadMessageThread("own-root", readContext: .sharedLog)
        let peer = RelayAgent(relay: ["name": ReceiptNetwork.peer])
        let outcome = await client.send("Reply", attachments: [], to: peer, alerts: false, threadID: "own-root")
        XCTAssertEqual(outcome, .accepted(messageID: "thread_reply"))
        await waitUntilQuiet()
        XCTAssertEqual(threadRequests.filter { $0.method == "POST" }.map(\.token), [firstToken])
        XCTAssertEqual(threadRequests.first?.token, ReceiptNetwork.workspaceKey)
        XCTAssertEqual(threadRequests.filter { $0.method == "GET" }.dropFirst().map(\.token), [firstToken])
    }

    func testOutsiderThreadPostNeverUsesWorkspaceReadCredential() async throws {
        await signIn()
        net.outsiderThreadIDs = ["foreign-root"]
        net.threadPages["foreign-root"] = ["parent": threadRow("foreign-root"), "replies": []]
        _ = try await client.loadMessageThread("foreign-root", readContext: .sharedLog)
        let outcome = await client.send("Reply", attachments: [], to: RelayAgent(relay: ["name": ReceiptNetwork.peer]),
                                        alerts: false, threadID: "foreign-root")
        XCTAssertEqual(outcome, .failed)
        XCTAssertEqual(threadRequests.filter { $0.method == "POST" }.map(\.token), [firstToken])
    }

}
