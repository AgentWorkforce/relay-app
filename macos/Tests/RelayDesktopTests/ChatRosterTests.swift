import XCTest
@testable import RelayDesktopCore

final class ChatRosterTests: XCTestCase {
    func testChatKeepsExactRemoteAddressesAndReadableLocalHistory() {
        let now: Int64 = 1_000_000
        let live = LocalSession(live: true,
                               registration: SessionRegistration(addedBySession: false, address: "bot@this", alias: "build", name: "bot"),
                               suggestedName: "bot", target: Target(id: "local", kind: .codex), title: "Workspace",
                               updatedAtMs: now - 20)
        let ended = UploadSession(included: false, isAgent: false, sessionId: "old", source: "codex",
                                  status: .notShared, title: "Previous work")
        let rows = LocalSessionRow.merge(uploads: [ended], sessions: [live])
        let roster = [
            RosterAgent(address: "bot@this", description: "", isSelf: true, kind: "agent", liveness: .live,
                        name: "bot", status: "active", where: .thisComputer),
            RosterAgent(activity: AgentActivity(doing: "Checking tests", turn: .idle),
                        address: "bot@remote", description: "", host: "Laptop", isSelf: true, kind: "agent",
                        liveness: .live, name: "bot", status: "active", where: .otherDesktop),
        ]
        let agents = ChatAgent.list(rows: rows, roster: roster, localAgents: [], summaries: [:], now: now)

        XCTAssertEqual(agents.map(\.activity), [.working, .ended, .idle])
        XCTAssertEqual(agents[0].relayNames, ["bot", "build"])
        XCTAssertEqual(agents[2].id, .elsewhere("bot@remote"))
        XCTAssertTrue(agents[2].matches("checking tests"))
        XCTAssertFalse(ChatStatusFilter.running.includes(agents[1].activity))
        XCTAssertTrue(ChatStatusFilter.all.includes(agents[1].activity))
    }

    func testDeliveryFrameKeepsBodyAndOnlyNamesAnAttributedSender() {
        let delivered = ChatRelayMessage("""
            [via Agent Relay — from @sender · message 123456 · ref 12]
            [reply: send over Agent Relay]

            Which test failed?
            [end of Agent Relay message · ref 12]
            """, throughRelay: false)
        XCTAssertEqual(delivered?.label, "⇄ Agent Relay · from @sender")
        XCTAssertEqual(delivered?.body, "Which test failed?")
        XCTAssertEqual(ChatRelayMessage("[via Agent Relay from @sender]\nHello", throughRelay: false)?.label, "⇄ Agent Relay")
        XCTAssertNil(ChatRelayMessage("an ordinary local turn", throughRelay: false))
        XCTAssertEqual(ChatRelayMessage("continue the task", throughRelay: true)?.body, "continue the task")
    }
}
