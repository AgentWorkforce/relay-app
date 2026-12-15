import XCTest
@testable import AgentRelayiPad

@MainActor final class OwnerInboxPushTests: XCTestCase {
    private func payload(_ id: String = "opaque-alert-1") -> [AnyHashable: Any] {
        ["aps": ["alert": ["title": "Needs your input"]], "owner_inbox": ["version": 1, "notification_id": id]]
    }
    func testGenericHintDoesNotTrustRoutingOrDecisions() throws {
        var value = payload()
        value["approve_url"] = "https://example.com/approve"
        value["decision"] = "approve"
        value["workspace_id"] = "another-workspace"
        XCTAssertEqual(try XCTUnwrap(OwnerInboxPush(value)).notificationID, "opaque-alert-1")
        XCTAssertNil(OwnerInboxPush(["conversation_id": "dm_builder"]))
        XCTAssertNil(OwnerInboxPush(["approve_url": "https://example.com/approve"]))
    }
    func testMalformedAndFutureHintsAreNotInboxNavigation() {
        for hint: [String: Any] in [
            ["version": true, "notification_id": "id"],
            ["version": 2, "notification_id": "id"],
            ["version": "1", "notification_id": "id"],
            ["version": 1, "notification_id": ""],
            ["version": 1, "notification_id": "https://example.com"],
            ["version": 1, "notification_id": String(repeating: "a", count: 129)],
            ["version": 1]
        ] { XCTAssertNil(OwnerInboxPush(["owner_inbox": hint])) }
    }
    func testDisplayDeduplicatesButTapStillNavigatesOnceAfterSignIn() throws {
        let state = RelayPushState()
        let hint = try XCTUnwrap(OwnerInboxPush(payload()))
        XCTAssertTrue(state.receiveOwnerInboxPush(hint, tapped: false))
        XCTAssertFalse(state.pendingOwnerInbox)
        XCTAssertFalse(state.receiveOwnerInboxPush(hint, tapped: false))
        XCTAssertFalse(state.receiveOwnerInboxPush(hint, tapped: true))
        XCTAssertFalse(state.takePendingOwnerInbox(signedIn: false))
        XCTAssertTrue(state.pendingOwnerInbox)
        XCTAssertTrue(state.takePendingOwnerInbox(signedIn: true))
        XCTAssertFalse(state.takePendingOwnerInbox(signedIn: true))
    }
    func testDistinctNotificationsAndBoundedJournal() throws {
        var journal = OwnerInboxPushJournal()
        for n in 0..<513 {
            XCTAssertTrue(journal.receive(try XCTUnwrap(OwnerInboxPush(payload("alert-\(n)")))))
        }
        XCTAssertFalse(journal.receive(try XCTUnwrap(OwnerInboxPush(payload("alert-512")))))
        XCTAssertTrue(journal.receive(try XCTUnwrap(OwnerInboxPush(payload("alert-0")))))
    }
    func testJournalSurvivesRelaunchWithoutPersistingRequestData() throws {
        let suite = "OwnerInboxPushTests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let hint = try XCTUnwrap(OwnerInboxPush(payload()))
        var first = OwnerInboxPushJournal(defaults: defaults)
        XCTAssertTrue(first.receive(hint))
        var reopened = OwnerInboxPushJournal(defaults: defaults)
        XCTAssertFalse(reopened.receive(hint))
        XCTAssertEqual(defaults.stringArray(forKey: "relay.ownerInboxNoticeIDs.v1"), [hint.notificationID])
    }
}
