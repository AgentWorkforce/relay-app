import XCTest

/// Receipts under outgoing messages. In the Alpha scheme an agent opens as
/// its session log from Sessions; otherwise it opens as a direct message
/// from Messages. Both show the same states.
final class MessageDeliveryUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    /// `proof`: the fixture keeps the person's agent ID, as a Cloud
    /// credential answer would.
    private func open(_ name: String, proof: Bool = false, extra: [String] = [], alphaOnly: Bool = false) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"] + (proof ? ["-RelayUITestPersonProof"] : []) + extra
        app.launch()
        if app.buttons["Toggle navigation menu"].waitForExistence(timeout: 15) {
            // The drawer starts open at iPad width.
            if !app.buttons["Sessions"].firstMatch.exists { app.buttons["Toggle navigation menu"].tap() }
            app.buttons["Sessions"].firstMatch.tap()
        } else if alphaOnly {
            throw XCTSkip("Requires the Alpha scheme")
        } else if app.buttons["Messages"].waitForExistence(timeout: 15) {
            app.buttons["Messages"].firstMatch.tap()
        }
        let row = app.staticTexts[name].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 15))
        row.tap()
        return app
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func statuses(_ app: XCUIApplication, _ format: String) -> XCUIElementQuery {
        app.staticTexts.matching(identifier: "Delivery status").matching(NSPredicate(format: format))
    }

    private let delivered = "label BEGINSWITH 'Delivered ' AND NOT label CONTAINS 'Read'"
    private let read = "label BEGINSWITH 'Delivered ' AND label CONTAINS ' · Read '"
    private let unknown = "label == 'Sent · delivery unknown'"

    /// The fixture serves an accepted delivery row for the builder's exact
    /// agent ID, and the person's last message carries the person's agent ID.
    func testAcceptedRowForThePersonsMessageShowsDelivered() throws {
        let app = try open("builder", proof: true)
        XCTAssertTrue(statuses(app, delivered).firstMatch.waitForExistence(timeout: 15))
        XCTAssertFalse(statuses(app, read).firstMatch.exists)
        attach(app, "delivered")
    }

    /// The builder's adapter attested an explicit consume, and its roster
    /// record states it is an agent.
    func testExplicitConsumeForATypedAgentShowsRead() throws {
        let app = try open("builder", proof: true, extra: ["-RelayUITestConsumeEvidence", "-RelayUITestTypedAgent"])
        XCTAssertTrue(statuses(app, read).firstMatch.waitForExistence(timeout: 15))
        attach(app, "read")
    }

    /// The same evidence while the builder's record states no type: not
    /// known to be an agent, so at most Delivered.
    func testExplicitConsumeWithoutAnAgentTypeShowsDelivered() throws {
        let app = try open("builder", proof: true, extra: ["-RelayUITestConsumeEvidence"])
        XCTAssertTrue(statuses(app, delivered).firstMatch.waitForExistence(timeout: 15))
        XCTAssertFalse(statuses(app, read).firstMatch.waitForExistence(timeout: 4))
        attach(app, "delivered-untyped")
    }

    /// The same row with no proof of the person who sent it is not looked up.
    func testAcceptedRowWithoutPersonProofShowsUnknown() throws {
        let app = try open("builder")
        XCTAssertTrue(statuses(app, unknown).firstMatch.waitForExistence(timeout: 15))
        // Give any lookup after the history load time to land.
        XCTAssertFalse(statuses(app, "NOT (\(unknown))").firstMatch.waitForExistence(timeout: 6))
        attach(app, "unknown-without-person-proof")
    }

    func testMessageWithoutEvidenceShowsUnknown() throws {
        let app = try open("reviewer", proof: true)
        XCTAssertTrue(statuses(app, unknown).firstMatch.waitForExistence(timeout: 15))
        attach(app, "unknown")
    }

    /// Every message the person sent has its own receipt, not only the last.
    func testEarlierMessagesKeepTheirOwnReceipts() throws {
        let app = try open("builder", proof: true, extra: ["-RelayUITestReceiptHistory", "-RelayUITestTypedAgent"])
        for state in [delivered, read, unknown, "label == 'Sent'"] {
            XCTAssertTrue(statuses(app, state).firstMatch.waitForExistence(timeout: 15), state)
            XCTAssertEqual(statuses(app, state).count, 1, state)
        }
        attach(app, "each-message")
    }

    /// Messages between agents in a session log, which the person did not send.
    func testAgentMessagesInASessionLogShowReceipts() throws {
        let app = try open("builder", extra: ["-RelayUITestAgentLog", "-RelayUITestAgentLogUnshared", "-RelayUITestTypedAgent"],
                           alphaOnly: true)
        XCTAssertTrue(statuses(app, read).firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(statuses(app, delivered).firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(statuses(app, unknown).firstMatch.waitForExistence(timeout: 20))
        attach(app, "session-log")
    }

    /// A direct message another person sent the agent is theirs to follow:
    /// even with an accepted row on the server it shows no receipt, and the
    /// agents' messages keep theirs.
    func testAnotherPersonsMessageInASessionLogShowsNoReceipt() throws {
        let app = try open("builder", extra: ["-RelayUITestAgentLog", "-RelayUITestAgentLogUnshared", "-RelayUITestTypedAgent",
                                              "-RelayUITestAgentLogPerson"], alphaOnly: true)
        XCTAssertTrue(app.staticTexts["Can you pause the rollout?"].waitForExistence(timeout: 15))
        XCTAssertTrue(statuses(app, read).firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(statuses(app, delivered).firstMatch.waitForExistence(timeout: 15))
        // The live third agent message arrives with the second read; by then
        // every visible row has had its lookup.
        XCTAssertTrue(statuses(app, unknown).firstMatch.waitForExistence(timeout: 20))
        XCTAssertFalse(statuses(app, "SELF == SELF").element(boundBy: 3).waitForExistence(timeout: 6),
                       "only the three agent messages have receipts")
        XCTAssertEqual(statuses(app, delivered).count, 1)
        attach(app, "session-log-person")
    }
}
