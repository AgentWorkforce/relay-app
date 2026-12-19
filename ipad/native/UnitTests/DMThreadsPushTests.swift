import XCTest
@testable import AgentRelayiPad

/// Thread reply notifications (relaycast-cloud #419) and the server read
/// cursor (relaycast #772), without a client.
@MainActor
final class DMThreadsPushTests: XCTestCase {

    // As relaycast-cloud sends a DM thread reply push.
    private let threadPush: [AnyHashable: Any] = [
        "aps": ["alert": ["title": "layered-lead", "body": "Invented"]],
        "kind": "mobile_dm", "conversation_id": "dm_1", "message_id": "125",
        "thread_id": "123", "reply_to_message_id": "124",
    ]

    private func reply(_ id: String) -> RelayMessage {
        RelayMessage(["id": id, "agent_name": "skip", "text": "Invented", "created_at": "2026-11-01T10:00:00.000Z",
                      "thread_id": "1"], index: 0)
    }

    func testAThreadReplyPushTargetsItsThread() {
        XCTAssertEqual(RelayNotificationTarget(threadPush),
                       .thread(DMThreadEvent(conversationID: "dm_1", messageID: "125", threadID: "123",
                                             replyToMessageID: "124")))
    }

    func testAPushWithoutAUsableThreadIDTargetsTheDM() {
        var plain = threadPush
        plain["thread_id"] = nil
        plain["reply_to_message_id"] = nil
        XCTAssertEqual(RelayNotificationTarget(plain), .conversation("dm_1"))
        for unusable: Any in ["", NSNull(), "dm_1", 123] {
            var push = threadPush
            push["thread_id"] = unusable
            XCTAssertEqual(RelayNotificationTarget(push), .conversation("dm_1"), "thread_id \(unusable)")
        }
    }

    func testChannelAndUnknownPushes() {
        XCTAssertEqual(RelayNotificationTarget(["channel_name": "general"]), .channel("general"))
        XCTAssertNil(RelayNotificationTarget(["aps": ["alert": "x"]]))
    }

    func testATappedThreadWaitsWithItsConversationAndOpensOnce() {
        let state = RelayPushState()
        let builder = RelayAgent(conversation: ["participants": [["agent_name": "builder"]]])
        state.open(RelayNotificationTarget(threadPush)!)
        XCTAssertEqual(state.pendingConversationID, "dm_1")
        XCTAssertNil(state.takePendingNotification { _ in nil }, "Waits for the roster")
        let opened = state.takePendingNotification { $0 == "dm_1" ? builder : nil }
        XCTAssertEqual(opened?.agent, builder)
        XCTAssertEqual(opened?.thread?.threadID, "123")
        XCTAssertNil(state.pendingThread)
        XCTAssertNil(state.takePendingNotification { _ in builder })
    }

    func testANewerTapReplacesAPendingThread() {
        let state = RelayPushState()
        let builder = RelayAgent(conversation: ["participants": [["agent_name": "builder"]]])
        state.open(RelayNotificationTarget(threadPush)!)
        state.open(.conversation("dm_1"))
        XCTAssertNil(state.takePendingNotification { _ in builder }?.thread, "A plain tap on the same DM opens only the DM")

        state.open(RelayNotificationTarget(threadPush)!)
        state.open(.conversation("dm_2"))
        XCTAssertNil(state.pendingThread, "Another DM's tap drops the thread")

        state.open(RelayNotificationTarget(threadPush)!)
        state.pendingConversationID = "dm_1"
        XCTAssertNotNil(state.pendingThread, "Re-arming the same DM keeps its thread")
    }

    func testTheCursorIsShownOnlyByAThreadReadThatCarriesIt() {
        XCTAssertFalse(DMThreadServerRead.advertised(by: ["id": "1", "reply_count": 2]))
        XCTAssertTrue(DMThreadServerRead.advertised(by: ["id": "1", "unread_reply_count": 0, "last_read_reply_id": NSNull()]))
        XCTAssertNil(DMThreadServerRead.lastRead(in: ["last_read_reply_id": NSNull()]))
        XCTAssertEqual(DMThreadServerRead.lastRead(in: ["last_read_reply_id": "9"]), "9")
    }

    func testTheCursorPathEncodesItsIDs() {
        XCTAssertEqual(DMThreadServerRead.path(conversationID: "dm_1", rootID: "123"), "/dm/dm_1/threads/123/read")
        XCTAssertEqual(DMThreadServerRead.path(conversationID: "dm/1", rootID: "a b"), "/dm/dm%2F1/threads/a%20b/read")
    }

    func testTheCursorMovesOnlyForward() {
        let replies = [reply("99"), reply("100"), reply("98")]
        XCTAssertEqual(DMThreadServerRead.cursor(replies: replies, serverLastRead: nil, lastSent: nil), "100",
                       "Numeric order: 100 is newer than 99")
        XCTAssertNil(DMThreadServerRead.cursor(replies: replies, serverLastRead: "100", lastSent: nil))
        XCTAssertNil(DMThreadServerRead.cursor(replies: replies, serverLastRead: nil, lastSent: "1000"))
        XCTAssertEqual(DMThreadServerRead.cursor(replies: replies, serverLastRead: "99", lastSent: "98"), "100")
        XCTAssertNil(DMThreadServerRead.cursor(replies: [], serverLastRead: nil, lastSent: nil))
        let unsent = RelayMessage(["agent_name": "me", "text": "pending"], index: 7)
        XCTAssertNil(DMThreadServerRead.cursor(replies: [unsent], serverLastRead: nil, lastSent: nil),
                     "A reply without a server ID is never a cursor")
    }

    func testColdLaunchTapSurvivesUntilTheRosterArrives() {
        let state = RelayPushState()
        state.open(RelayNotificationTarget(threadPush)!)
        // No view or observer existed when the notification delegate fired.
        XCTAssertNil(state.takePendingNotification { _ in nil })
        let peer = RelayAgent(conversation: ["participants": [["agent_name": "builder"]]])
        XCTAssertEqual(state.takePendingNotification { _ in peer }?.thread?.conversationID, "dm_1")
        XCTAssertNil(state.takePendingNotification { _ in peer })
    }

    func testClearingPendingTapsDropsBothKindsAndTheThread() {
        let state = RelayPushState()
        state.open(RelayNotificationTarget(threadPush)!)
        state.open(.channel("general"))
        state.clearPendingNotifications()
        XCTAssertNil(state.pendingConversationID)
        XCTAssertNil(state.pendingThread)
        XCTAssertNil(state.pendingChannelName)
    }

    func testConcurrentServerCursorAnswersMergeMonotonically() {
        var known: String? = "99"
        known = DMThreadServerRead.newest(known, "101")
        known = DMThreadServerRead.newest(known, "100")
        known = DMThreadServerRead.newest(known, nil)
        XCTAssertEqual(known, "101")
    }

    func testFailuresSayWhetherToStopRefuseOrRetry() {
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 404)), .unsupported)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 405)), .unsupported)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 501)), .unsupported)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 404, code: "thread_not_found")), .refused)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 404, code: "not_found")), .refused)
        for code in ["conversation_not_found", "message_not_found", "NOT_FOUND", "future_entity_missing"] {
            XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 404, code: code)), .refused)
        }
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 404, code: "route_not_found")), .unsupported)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 400)), .refused)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 503)), .retry)
        XCTAssertEqual(DMThreadServerRead.failure(RelayAPIError(message: "", status: 429)), .retry)
        XCTAssertEqual(DMThreadServerRead.failure(URLError(.notConnectedToInternet)), .retry)
    }
}
