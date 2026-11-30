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
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: offline).text, "Queued — recipient last reported offline")
        XCTAssertEqual(MessageDelivery.note(.queued, recipient: offline).tone, .waiting)
        XCTAssertEqual(MessageDelivery.note(.delivered, recipient: offline).text, "Handed to recipient host — input acceptance unknown")
        XCTAssertEqual(MessageDelivery.note(.delivered, recipient: offline).tone, .waiting)
        XCTAssertEqual(MessageDelivery.note(.pickedUp, recipient: nil).text, "No longer pending—read unknown")
        XCTAssertEqual(MessageDelivery.note(.pickedUp, recipient: nil).tone, .unknown)
        XCTAssertEqual(MessageDelivery.note(.heldForApproval, recipient: nil).text, "Held for approval in Claude Code")
        XCTAssertEqual(MessageDelivery.note(.heldForApproval, recipient: nil).tone, .waiting)
        XCTAssertEqual(MessageDelivery.note(.noSuchAgent, recipient: nil).tone, .failed)
        XCTAssertEqual(MessageDelivery.note(nil, recipient: live).text, "Sent — delivery unknown")
    }

    func testDelayedOrDuplicateRosterReadsDoNotRegressOneMessage() {
        XCTAssertEqual(MessageDelivery.advanced(nil, observed: .queued), .queued)
        XCTAssertNil(MessageDelivery.advanced(nil, observed: .noSuchAgent))
        XCTAssertEqual(MessageDelivery.advanced(.queued, observed: .delivered), .delivered)
        XCTAssertEqual(MessageDelivery.advanced(.delivered, observed: .queued), .delivered)
        XCTAssertEqual(MessageDelivery.advanced(.heldForApproval, observed: .delivered), .heldForApproval)
        XCTAssertEqual(MessageDelivery.advanced(.pickedUp, observed: .heldForApproval), .heldForApproval)
        XCTAssertEqual(MessageDelivery.advanced(.heldForApproval, observed: .pickedUp), .pickedUp)
        XCTAssertEqual(MessageDelivery.advanced(.pickedUp, observed: .pickedUp), .pickedUp)
        XCTAssertEqual(MessageDelivery.advanced(.pickedUp, observed: nil), .pickedUp)
        XCTAssertEqual(MessageDelivery.advanced(.queued, observed: .noSuchAgent), .queued)
    }

    func testARecipientThatIsNotRunningIsWarnedAbout() {
        XCTAssertNil(MessageDelivery.warning(for: Recipient(agent: agent(.live), known: true)))
        XCTAssertNil(MessageDelivery.warning(for: Recipient(agent: agent(.idle), known: true)))
        XCTAssertEqual(MessageDelivery.warning(for: Recipient(agent: agent(.offline), known: true)),
                       "@bot was last reported offline. Queue anyway?")
        XCTAssertTrue(MessageDelivery.queues(Recipient(agent: agent(.offline), known: true)))
        XCTAssertEqual(MessageDelivery.warning(for: Recipient(known: true)), "No agent has this name or address.")
        XCTAssertNil(MessageDelivery.warning(for: Recipient(known: false)), "another workspace says nothing")
    }

    func testTheConversationSaysWhetherAReplyIsExpected() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        let seen = Int64(now.timeIntervalSince1970 * 1_000) - 3_600_000
        let offline = MessageDelivery.replyNote(for: Recipient(agent: agent(.offline, lastSeenMs: seen), known: true), now: now)
        XCTAssertEqual(offline, "Recipient last reported offline, last seen 1 hour ago — reply timing unknown.")
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(agent: agent(.live), known: true), now: now),
                       "Relay sees agent — harness readiness unknown.")
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(agent: agent(.idle), known: true), now: now),
                       "Relay sees idle agent — harness readiness unknown.")
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(known: true), now: now), "No such agent — no reply is expected.")
        XCTAssertEqual(MessageDelivery.replyNote(for: Recipient(known: true), sentMessage: true, now: now),
                       "Recipient lookup changed — reply status unknown.")
        XCTAssertNil(MessageDelivery.replyNote(for: Recipient(known: false), now: now))
    }
}
