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

    /// Against a fake core: Home reads the person's conversation with
    /// `skip`, sends to `skip` by name with no voice request, and a send
    /// lost on the way is kept, not put back or sent again.
    func testHomeSendsToSkipAndKeepsALostSend() async {
        let core = FakeCore()
        defer { core.stop() }
        let listed = Locked<[[String: Any]]>([["id": "1", "mine": false, "sender": "skip", "text": "Morning."]])
        let fails = Locked<String?>(nil)
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        core.on("roster.get") { _ in ["known": false] }
        core.on("messages.history") { _ in ["identity": "ada", "messages": listed.value] }
        core.on("messages.mark_read") { _ in [:] }
        core.on("messages.send") { params in
            if let kind = fails.value { throw FakeCore.Failure(kind: kind, message: "No.") }
            listed.value.append(["id": "2", "mine": true, "sender": "ada", "text": params["text"] as? String ?? ""])
            return ["message_id": "2", "conversation_id": "c", "to": "skip", "recipient": ["known": false]]
        }
        let relay = RelayModel(client: CoreClient(socketPath: core.path), isApplicationActive: { true },
                               owner: { Self.ada })
        defer { relay.windowVisibilityChanged(false) }
        let panel = SkipPanelModel(client: CoreClient(socketPath: core.path),
                                   defaults: UserDefaults(suiteName: "skip-direct-\(UUID().uuidString)")!)
        let running = Task { await panel.run(identity: "site|ada|ws") }
        defer { running.cancel() }
        _ = await eventually { panel.isEnabled }

        relay.showHomeConversation(SkipDirect.endpoint)
        relay.windowVisibilityChanged(true)
        let read = await eventually(5) { relay.shownHistory(at: SkipDirect.endpoint)?.messages.count == 1 }
        XCTAssertTrue(read)
        XCTAssertEqual(core.lastParams("messages.history")?["endpoint"] as? String, "skip")
        XCTAssertTrue(Self.pinnedToAda(core.lastParams("messages.history")), "read only as ada")
        let marked = await eventually { core.callCount("messages.mark_read") == 1 }
        XCTAssertTrue(marked, "Home seen on screen marks Skip's reply read")
        XCTAssertTrue(Self.pinnedToAda(core.lastParams("messages.mark_read")), "marked only as ada")

        panel.draft = "What needs me?"
        await panel.sendDirect(relay: relay)
        let params = core.lastParams("messages.send")
        XCTAssertEqual(params?["to"] as? String, "skip")
        XCTAssertEqual(params?["text"] as? String, "What needs me?")
        XCTAssertNil(params?["voice_request_id"], "typed or dictated text is never a voice request")
        XCTAssertTrue(Self.pinnedToAda(params), "sent only as ada")
        XCTAssertEqual(panel.draft, "")
        let shown = await eventually { panel.direct.outgoing.isEmpty }
        XCTAssertTrue(shown, "the history lists it")

        fails.value = "relaycast_refused"
        panel.draft = "Refused"
        await panel.sendDirect(relay: relay)
        XCTAssertEqual(panel.draft, "Refused", "a refusal puts the text back")
        XCTAssertEqual(panel.directError, "No.")

        fails.value = "relaycast_unreachable"
        panel.draft = ""
        panel.draft = "Lost"
        await panel.sendDirect(relay: relay)
        XCTAssertEqual(panel.draft, "", "a send that may have arrived is not put back")
        XCTAssertEqual(panel.direct.outgoing.map(\.state), [.unconfirmed])
        let sends = core.callCount("messages.send")
        await relay.refreshConversation(SkipDirect.endpoint)
        XCTAssertEqual(core.callCount("messages.send"), sends, "never sent again on its own")
        panel.draft = "typed since"
        panel.retractDirect(panel.direct.outgoing[0].token)
        XCTAssertEqual(panel.draft, "Lost typed since", "sending again loses neither")
    }

    private static let ada = MessagingOwner(siteUrl: "https://agentrelay.example", userId: "ada", workspaceId: "ws")

    private static func pinnedToAda(_ params: [String: Any]?) -> Bool {
        guard let expect = params?["expect"] as? [String: Any] else { return false }
        return expect["site_url"] as? String == "https://agentrelay.example"
            && expect["user_id"] as? String == "ada" && expect["workspace_id"] as? String == "ws"
    }

    /// A send held in the core while the account switches: it carried
    /// ada's account, so the core sends it as ada or refuses it
    /// (`relay-node` messaging/owner tests), and its answer, a refusal
    /// included, never reaches the next person's composer or conversation.
    func testASendHeldAcrossAnAccountSwitchReachesNoOneElse() async {
        let core = FakeCore()
        defer { core.stop() }
        let release = DispatchSemaphore(value: 0)
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        core.on("roster.get") { _ in ["known": false] }
        core.on("messages.mark_read") { _ in [:] }
        core.on("messages.history") { _ in ["identity": "ada", "messages": []] }
        core.on("messages.send") { _ in
            release.wait()
            throw FakeCore.Failure(kind: "conflict", message: "Another account is signed in now.")
        }
        let who = Locked<MessagingOwner?>(Self.ada)
        let relay = RelayModel(client: CoreClient(socketPath: core.path), isApplicationActive: { true },
                               owner: { who.value })
        defer { relay.windowVisibilityChanged(false) }
        let panel = SkipPanelModel(client: CoreClient(socketPath: core.path),
                                   defaults: UserDefaults(suiteName: "skip-direct-\(UUID().uuidString)")!)
        var running = Task { await panel.run(identity: "site|ada|ws") }
        _ = await eventually { panel.isEnabled }
        relay.showHomeConversation(SkipDirect.endpoint)
        relay.windowVisibilityChanged(true)
        _ = await eventually(5) { relay.shownHistory(at: SkipDirect.endpoint) != nil }

        panel.draft = "Meant for ada"
        let sending = Task { await panel.sendDirect(relay: relay) }
        let held = await eventually { core.callCount("messages.send") == 1 }
        XCTAssertTrue(held)
        XCTAssertTrue(Self.pinnedToAda(core.lastParams("messages.send")))

        // Bob signs in while it is held.
        running.cancel()
        who.value = MessagingOwner(siteUrl: "https://agentrelay.example", userId: "bob", workspaceId: "ws")
        relay.accountChanged()
        running = Task { await panel.run(identity: "site|bob|ws") }
        defer { running.cancel() }
        _ = await eventually { panel.direct.owner == "site|bob|ws" }
        release.signal()
        await sending.value
        XCTAssertEqual(panel.draft, "", "ada's text never lands in bob's composer")
        XCTAssertNil(panel.directError)
        XCTAssertEqual(panel.direct.outgoing, [])
        let bobReads = await eventually(5) {
            (core.lastParams("messages.history")?["expect"] as? [String: Any])?["user_id"] as? String == "bob"
        }
        XCTAssertTrue(bobReads, "bob's conversation is read as bob")
    }

}
