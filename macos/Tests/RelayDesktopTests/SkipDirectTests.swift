import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// Home's conversation with Skip: the person's direct messages with `skip`
/// on the relay. `gtk/src/models/skip_direct.rs` and
/// `gtk/tests/linux_app_gtk/skip_panel.rs` cover GTK the same way.
@MainActor
final class SkipDirectTests: XCTestCase {
    private func message(_ id: String, mine: Bool, _ text: String) -> DirectMessage {
        DirectMessage(id: id, mine: mine, sender: mine ? "ada" : "skip", text: text)
    }

    func testOnlyARefusalAsMadeIsCertainlyUnsent() {
        for kind in ["invalid_params", "not_found", "refused", "relaycast_refused", "unauthorized", "not_signed_in"] {
            XCTAssertTrue(SkipDirect.neverSent(kind: kind), kind)
        }
        for kind in ["relaycast_unreachable", "internal", "core_unreachable", "shutting_down", "cloud_failed", ""] {
            XCTAssertFalse(SkipDirect.neverSent(kind: kind), kind)
        }
    }

    func testASendShowsUntilTheRelayListsItsID() {
        var direct = SkipDirect(owner: "site|ada|ws")
        let earlier = [message("1", mine: true, "hello"), message("2", mine: false, "Hi.")]
        XCTAssertNil(direct.begin("  "), "nothing to send")
        let token = direct.begin(" hello ")!
        XCTAssertNil(direct.begin("again"), "one send at a time")
        XCTAssertEqual(direct.lines(earlier).last, .init(id: "outgoing-\(token)", text: "hello", mine: true, state: .sending))

        XCTAssertNil(direct.answered(token, owner: "site|ada|ws", .sent("3")))
        XCTAssertEqual(direct.lines(earlier).last?.state, .sent)
        direct.read(earlier + [message("4", mine: true, "hello")], owner: "site|ada|ws")
        XCTAssertEqual(direct.outgoing.count, 1, "only its own id settles it")
        direct.read(earlier + [message("3", mine: true, "hello")], owner: "site|ada|ws")
        XCTAssertEqual(direct.outgoing, [])

        let unnumbered = direct.begin("no id")!
        XCTAssertNil(direct.answered(unnumbered, owner: "site|ada|ws", .sent(nil)))
        XCTAssertEqual(direct.outgoing, [], "taken without an id: its history shows it")
    }

    func testARefusedSendGoesBackAndALostOneStaysUntilThePersonDecides() {
        var direct = SkipDirect(owner: "o")
        let token = direct.begin("status?")!
        XCTAssertEqual(direct.answered(token, owner: "o", .rejected), "status?")
        XCTAssertEqual(direct.outgoing, [])

        let lost = direct.begin("status?")!
        XCTAssertNil(direct.answered(lost, owner: "o", .unknown))
        XCTAssertEqual(direct.lines([]).map(\.state), [.unconfirmed])
        // The same words sent from another device are another message: a
        // read never settles a lost send.
        direct.read([message("1", mine: true, "status?"), message("2", mine: true, "status?")], owner: "o")
        XCTAssertEqual(direct.lines([]).map(\.state), [.unconfirmed])
        XCTAssertNil(direct.retract(lost + 1))
        XCTAssertEqual(direct.retract(lost), "status?", "only the person settles it")
        XCTAssertEqual(direct.outgoing, [])
    }

    /// A, then B, then A again: an answer to A's send from before settles
    /// nothing A sent since, whether it was taken or refused.
    func testALateAnswerFromAnEarlierSessionSettlesNothingSentSince() {
        var direct = SkipDirect(owner: "site|ada|ws")
        let old = direct.begin("before the switch")!
        direct.follow("site|bob|ws")
        direct.follow("site|ada|ws")
        let new = direct.begin("after the switch")!
        XCTAssertNotEqual(old, new, "tokens are never reused")
        XCTAssertNil(direct.answered(old, owner: "site|ada|ws", .rejected))
        _ = direct.answered(old, owner: "site|ada|ws", .sent("9"))
        XCTAssertEqual(direct.outgoing.map(\.token), [new])
        XCTAssertEqual(direct.outgoing.first?.state, .sending, "the new send is still on its way")
    }

    func testTextPutBackKeepsWhatWasTyped() {
        XCTAssertEqual(SkipDirect.restored("Lost", into: ""), "Lost")
        XCTAssertEqual(SkipDirect.restored("Lost", into: "  "), "Lost")
        XCTAssertEqual(SkipDirect.restored("Lost", into: "typed since"), "Lost typed since")
    }

    func testTwoLostSendsOfTheSameWordsStayApart() {
        var direct = SkipDirect(owner: "o")
        let first = direct.begin("deploy")!
        _ = direct.answered(first, owner: "o", .unknown)
        let second = direct.begin("deploy")!
        _ = direct.answered(second, owner: "o", .unknown)
        direct.read([message("7", mine: true, "deploy")], owner: "o")
        XCTAssertEqual(direct.outgoing.map(\.token), [first, second])
        XCTAssertEqual(direct.retract(second), "deploy")
        XCTAssertEqual(direct.outgoing.map(\.token), [first])
    }

    func testAnotherOwnerStartsEmptyAndDropsTheOldAnswers() {
        var direct = SkipDirect(owner: "site|ada|ws")
        let token = direct.begin("mine")!
        XCTAssertTrue(direct.follow("site|bob|ws"))
        XCTAssertFalse(direct.follow("site|bob|ws"))
        XCTAssertEqual(direct.outgoing, [])
        XCTAssertNil(direct.answered(token, owner: "site|ada|ws", .rejected), "ada's refusal never reaches bob's composer")
        direct.read([message("9", mine: true, "x")], owner: "site|ada|ws")
        XCTAssertEqual(direct.outgoing, [])
        XCTAssertTrue(SkipDirect.awaitingReply([message("1", mine: true, "x")]))
        XCTAssertFalse(SkipDirect.awaitingReply([message("1", mine: true, "x"), message("2", mine: false, "y")]))
    }

}
