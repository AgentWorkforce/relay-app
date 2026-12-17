import XCTest
@testable import RelayDesktopCore

final class MessageDeliveryTests: XCTestCase {
    private func agent(_ liveness: Liveness, lastSeenMs: Int64? = nil) -> RosterAgent {
        RosterAgent(address: "bot@box", description: "", isSelf: false, kind: "agent", lastSeenMs: lastSeenMs,
                    liveness: liveness, name: "bot", status: liveness == .live ? "active" : "idle", where: .otherDesktop)
    }

    func testANoteSaysWhatRelaycastHoldsNeverWhatPresenceSuggests() {
        let live = Recipient(agent: agent(.live), known: true)
        let offline = Recipient(agent: agent(.offline), known: true)
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: live).text, "Queued — not yet handed to the agent")
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: offline).text, "Queued — agent not running")
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: offline).tone, .waiting)
        XCTAssertEqual(MessageDelivery.note(.delivered, recipient: offline).text, "Delivered")
        let noLongerQueued = MessageDelivery.note(.pickedUp, recipient: nil)
        XCTAssertEqual(noLongerQueued.text, "No longer queued — delivery unconfirmed")
        XCTAssertEqual(noLongerQueued.tone, .unknown)
        XCTAssertEqual(MessageDelivery.note(.heldForApproval, recipient: nil).text, "Held for approval in Claude Code")
        XCTAssertEqual(MessageDelivery.note(.heldForApproval, recipient: nil).tone, .waiting)
        XCTAssertEqual(MessageDelivery.note(.noSuchAgent, recipient: nil).tone, .failed)
        XCTAssertEqual(MessageDelivery.note(nil, recipient: live).text, "Sent — delivery unknown")
    }

    func testACopilotChatRefusesWhatYouSend() {
        let live = Recipient(agent: agent(.live), known: true)
        XCTAssertTrue(SessionKind.copilot.refusesOwnerInput)
        let session = LocalSession(live: true, suggestedName: "copilot", target: Target(id: "c", kind: .copilot), title: "Chat")
        XCTAssertTrue(session.refusesOwnerInput)
        let refused = MessageDelivery.note(.pickedUp, recipient: live, refusesOwnerInput: true)
        XCTAssertEqual(refused.text, "Refused — GitHub Copilot chats don’t take your messages through Agent Relay")
        XCTAssertEqual(refused.tone, .failed)
        XCTAssertEqual(MessageDelivery.ownerInputRefused,
                       "GitHub Copilot chats don’t take your messages through Agent Relay. Type in the Copilot chat itself; other agents can still message it.")
        // Only the state Relaycast no longer holds reads as refused.
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: live, refusesOwnerInput: true).text,
                       "Queued — not yet handed to the agent")
        XCTAssertEqual(MessageDelivery.note(.delivered, recipient: nil, refusesOwnerInput: true).text, "Delivered")
        XCTAssertEqual(MessageDelivery.note(nil, recipient: nil, refusesOwnerInput: true).text, "Sent — delivery unknown")
    }

    func testEveryOtherSessionKeepsItsNotes() {
        let live = Recipient(agent: agent(.live), known: true)
        let offline = Recipient(agent: agent(.offline), known: true)
        for kind in SessionKind.allCases where kind != .copilot {
            let refuses = LocalSession(live: true, suggestedName: "agent", target: Target(id: "k", kind: kind),
                                       title: "Agent").refusesOwnerInput
            XCTAssertFalse(refuses, "\(kind)")
            let pickedUp = MessageDelivery.note(.pickedUp, recipient: live, refusesOwnerInput: refuses)
            XCTAssertEqual(pickedUp.text, "No longer queued — delivery unconfirmed", "\(kind)")
            XCTAssertEqual(pickedUp.tone, .unknown, "\(kind)")
            let queuedOffline = MessageDelivery.note(.queued, recipient: offline, refusesOwnerInput: refuses)
            XCTAssertEqual(queuedOffline.text, "Queued — agent not running", "\(kind)")
            XCTAssertEqual(queuedOffline.tone, .waiting, "\(kind)")
            let queued = MessageDelivery.note(.queued, recipient: live, refusesOwnerInput: refuses)
            XCTAssertEqual(queued.text, "Queued — not yet handed to the agent", "\(kind)")
            XCTAssertEqual(queued.tone, .waiting, "\(kind)")
            for state in [nil, .delivered, .heldForApproval, .noSuchAgent] as [MessageState?] {
                let checked = MessageDelivery.note(state, recipient: live, refusesOwnerInput: refuses)
                let before = MessageDelivery.note(state, recipient: live)
                XCTAssertEqual(checked.text, before.text, "\(kind)")
                XCTAssertEqual(checked.tone, before.tone, "\(kind)")
            }
        }
    }

    func testARecipientThatIsNotRunningIsWarnedAbout() {
        XCTAssertNil(MessageDelivery.warning(for: Recipient(agent: agent(.live), known: true)))
        XCTAssertNil(MessageDelivery.warning(for: Recipient(agent: agent(.idle), known: true)))
        XCTAssertEqual(MessageDelivery.warning(for: Recipient(agent: agent(.offline), known: true)),
                       "@bot is not running right now. Queue anyway?")
        XCTAssertTrue(MessageDelivery.queues(Recipient(agent: agent(.offline), known: true)))
        XCTAssertEqual(MessageDelivery.warning(for: Recipient(known: true)), "No agent has this name or address.")
        XCTAssertNil(MessageDelivery.warning(for: Recipient(known: false)), "another workspace says nothing")
    }

    func testTheConversationSaysWhetherAReplyIsExpected() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        let seen = Int64(now.timeIntervalSince1970 * 1_000) - 3_600_000
        let offline = MessageDelivery.replyNote(for: Recipient(agent: agent(.offline, lastSeenMs: seen), known: true), now: now)
        XCTAssertEqual(offline, "Not running, last seen 1 hour ago — no reply until it runs again.")
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(agent: agent(.live), known: true), now: now),
                       "Running — a reply can come any time.")
        XCTAssertTrue(MessageDelivery.replyNote(for: Recipient(agent: agent(.idle), known: true), now: now)?.hasPrefix("Idle") == true)
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(known: true), now: now), "No such agent — no reply is expected.")
        XCTAssertNil(MessageDelivery.replyNote(for: Recipient(known: false), now: now))
    }
}
