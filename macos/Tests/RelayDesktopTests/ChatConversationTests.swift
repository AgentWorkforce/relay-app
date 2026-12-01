import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class ChatConversationTests: XCTestCase {
    func testConversationMarksReadOnlyWhenVisibleAndSelected() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("roster.get") { _ in ["known": false] }
        core.on("messages.history") { params in
            if params["endpoint"] as? String != "bot@desk" {
                return ["identity": "ada", "messages": []]
            }
            return ["identity": "ada", "messages": [
                ["id": "9", "mine": false, "sender": "bot", "text": "Earlier reply"],
                ["id": "10", "mine": false, "sender": "bot", "text": "Latest reply"],
                ["id": "11", "mine": true, "sender": "ada", "text": "My message"],
            ]]
        }
        core.on("messages.mark_read") { _ in [:] }
        let relay = RelayModel(client: CoreClient(socketPath: core.path), isApplicationActive: { true })
        defer { relay.windowVisibilityChanged(false) }

        relay.showChatConversation("bot@desk")
        await relay.loadConversation("bot@desk")
        XCTAssertEqual(core.callCount("messages.mark_read"), 0, "A hidden window cannot mark a conversation read.")

        relay.showChatConversation("other@desk")
        relay.windowVisibilityChanged(true)
        await relay.loadConversation("bot@desk")
        XCTAssertEqual(core.callCount("messages.mark_read"), 0, "An unselected conversation remains unread.")

        relay.showChatConversation("bot@desk")
        await relay.loadConversation("bot@desk")
        let marked = await eventually { core.callCount("messages.mark_read") == 1 }
        XCTAssertTrue(marked)
        XCTAssertEqual(core.lastParams("messages.mark_read")?["message_id"] as? String, "10")
        await relay.loadConversation("bot@desk")
        XCTAssertEqual(core.callCount("messages.mark_read"), 1, "Re-reading the same newest message does not mark it twice.")
    }

    func testLateHistorySuccessAndFailureCannotRestoreAnEarlierAccount() async {
        for fails in [false, true] {
            let core = FakeCore()
            defer { core.stop() }
            let release = DispatchSemaphore(value: 0)
            defer { release.signal() }
            core.on("messages.history") { _ in
                release.wait()
                if fails {
                    throw FakeCore.Failure(kind: "relaycast_unreachable", message: "Old conversation failed.")
                }
                return ["identity": "ada", "messages": [["id": "1", "mine": false, "sender": "bot", "text": "Old reply"]]]
            }
            let relay = RelayModel(client: CoreClient(socketPath: core.path))
            relay.showChatConversation("bot@desk")
            let pending = Task { await relay.loadConversation("bot@desk") }
            let held = await eventually { core.callCount("messages.history") == 1 }
            XCTAssertTrue(held)

            relay.accountChanged()
            relay.showChatConversation("bot@desk")
            release.signal()
            await pending.value

            XCTAssertNil(relay.conversation)
            XCTAssertNil(relay.conversationError)
            XCTAssertFalse(relay.isLoadingConversation)
        }
    }
}
