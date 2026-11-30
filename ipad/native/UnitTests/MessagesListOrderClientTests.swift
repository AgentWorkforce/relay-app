import XCTest
@testable import AgentRelayiPad

/// The Messages list order as RelayClient produces it, against an in-memory
/// Relaycast (the Debug fixture hook in `api()`, as in
/// `ConversationReadStateClientTests`): no account, token or network.
private let me = "unit-order-person"
private let workspace = "unit-order-workspace"

@MainActor
final class MessagesListOrderClientTests: XCTestCase {

    /// The server: four conversations, newest first, each with one incoming
    /// message at an interleaved invented time.
    private final class FakeRelay {
        let peers = ["peer-a", "peer-b", "peer-c", "peer-d"]
        let minutes = ["peer-a": 40, "peer-b": 30, "peer-c": 20, "peer-d": 10]
        var unread: Set<String> = []
        var reads: [String] = []

        func conversationID(_ peer: String) -> String { "dm_\(peer)" }
        func messageID(_ peer: String) -> String { "m_\(peer)" }
        func time(_ peer: String) -> String { "2026-11-01T10:\(minutes[peer]!):00.000Z" }

        func respond(_ path: String, _ method: String, _ body: JSONObject?) -> Any? {
            if path == "/inbox" {
                let dms: [JSONObject] = peers.filter(unread.contains).map {
                    ["conversation_id": conversationID($0), "from": $0, "unread_count": 1,
                     "last_message": ["id": messageID($0), "text": "Invented", "created_at": time($0)]]
                }
                return ["unread_channels": [JSONObject](), "mentions": [JSONObject](), "unread_dms": dms,
                        "recent_reactions": [JSONObject]()] as JSONObject
            }
            if method == "POST", path.hasPrefix("/messages/"), path.hasSuffix("/read") {
                let id = String(path.dropFirst("/messages/".count).dropLast("/read".count))
                reads.append(id)
                if let peer = peers.first(where: { messageID($0) == id }) { unread.remove(peer) }
                return JSONObject()
            }
            if path == "/dm/conversations" {
                return peers.map { peer -> JSONObject in
                    ["id": conversationID(peer),
                     "participants": [["agent_name": me, "agent_id": "a_me"], ["agent_name": peer, "agent_id": "a_\(peer)"]],
                     "last_message": ["id": messageID(peer), "agent_id": "a_\(peer)", "agent_name": peer,
                                      "text": "Invented", "created_at": time(peer)]]
                }
            }
            if let peer = peers.first(where: { path.hasPrefix("/dm/\(conversationID($0))/messages") }) {
                return [["id": messageID(peer), "agent_name": peer, "agent_id": "a_\(peer)", "text": "Invented text",
                         "created_at": time(peer)] as JSONObject]
            }
            if path.hasPrefix("/agents?") || path == "/agents" {
                return peers.map { ["name": $0, "type": "human", "status": "online"] as JSONObject }
            }
            if path == "/nodes" || path == "/channels" || path.hasSuffix("/readers") { return [JSONObject]() }
            return JSONObject()
        }
    }

    private var server = FakeRelay()
    private var savedName: String?
    private var savedPushToken: String?
    private var client: RelayClient!

    private var storageKeys: [String] {
        ["seen", "baseline", "carryOverFailures", "hidden"].map { "relay.mobileUnread.\(workspace).\(me).\($0)" }
    }

    override func setUp() async throws {
        savedName = UserDefaults.standard.string(forKey: "relay.mobileName")
        UserDefaults.standard.set(me, forKey: "relay.mobileName")
        storageKeys.forEach(UserDefaults.standard.removeObject(forKey:))
        savedPushToken = RelayPushState.shared.token
        RelayPushState.shared.token = nil
        server = FakeRelay()
        let server = server
        RelayUITestFixture.unitTestResponder = { server.respond($0, $1, $2) }
        client = RelayClient()
        client.paired = true
        client.cloudWorkspaceID = workspace
        client.isAppActive = { true }
        client.notificationCenter = RelayNotificationCenter(delivered: { [] }, remove: { _ in }, post: { _ in })
    }

    override func tearDown() async throws {
        RelayUITestFixture.unitTestResponder = nil
        client = nil
        RelayPushState.shared.token = savedPushToken
        storageKeys.forEach(UserDefaults.standard.removeObject(forKey:))
        if let savedName { UserDefaults.standard.set(savedName, forKey: "relay.mobileName") }
        else { UserDefaults.standard.removeObject(forKey: "relay.mobileName") }
    }

    private var ordered: [String] {
        client.messagesOrdered(client.conversations, pinned: []).map(\.name)
    }

    func testAReloadPutsUnreadConversationsFirstInRecencyOrder() async {
        server.unread = ["peer-b", "peer-d"]
        await client.refresh()
        XCTAssertEqual(client.conversations.map(\.name), ["peer-a", "peer-b", "peer-c", "peer-d"], "The server's order")
        XCTAssertEqual(ordered, ["peer-b", "peer-d", "peer-a", "peer-c"])
        // A pin still leads.
        XCTAssertEqual(client.messagesOrdered(client.conversations, pinned: ["conversation:peer-c"]).map(\.name),
                       ["peer-c", "peer-b", "peer-d", "peer-a"])
    }

    func testReadingAConversationMovesItBackWithoutAReload() async throws {
        server.unread = ["peer-b", "peer-d"]
        await client.refresh()
        XCTAssertEqual(ordered, ["peer-b", "peer-d", "peer-a", "peer-c"])

        let agent = try XCTUnwrap(client.conversations.first { $0.name == "peer-b" })
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        XCTAssertEqual(server.reads, ["m_peer-b"])
        // No reload since: the read alone reorders the list.
        XCTAssertEqual(ordered, ["peer-d", "peer-a", "peer-b", "peer-c"])
    }

    func testAnIncomingMessageMovesAConversationIntoTheUnreadGroup() async {
        server.unread = ["peer-d"]
        await client.refresh()
        XCTAssertEqual(ordered, ["peer-d", "peer-a", "peer-b", "peer-c"])

        // The server now has peer-c unread; a push makes the app reload.
        server.unread = ["peer-c", "peer-d"]
        await client.pollMessages()
        XCTAssertEqual(ordered, ["peer-c", "peer-d", "peer-a", "peer-b"])
        XCTAssertTrue(server.reads.isEmpty)
    }
}
