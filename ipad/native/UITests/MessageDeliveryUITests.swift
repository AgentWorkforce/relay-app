import XCTest

final class MessageDeliveryUITests: XCTestCase {
    /// `proof`: the fixture keeps the person's agent ID, as a Cloud
    /// credential answer would.
    private func open(_ name: String, proof: Bool = false, extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"] + (proof ? ["-RelayUITestPersonProof"] : []) + extra
        app.launch()
        if app.buttons["Messages"].waitForExistence(timeout: 15) { app.buttons["Messages"].firstMatch.tap() }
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

    /// The fixture serves an accepted delivery row for the builder's exact
    /// agent ID, and the person's last message carries the person's agent ID.
    func testAcceptedRowForThePersonsMessageShowsAccepted() throws {
        let app = open("builder", proof: true)
        XCTAssertTrue(app.staticTexts["Ship it"].waitForExistence(timeout: 10))
        let status = app.staticTexts["Delivery status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        let accepted = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'Accepted'"), object: status)
        XCTAssertEqual(XCTWaiter.wait(for: [accepted], timeout: 10), .completed, "the status reads \(status.label)")
        for wording in ["Delivered", "Read"] {
            XCTAssertFalse(app.staticTexts[wording].exists, wording)
        }
        attach(app, "accepted")
    }

    /// The builder's adapter attested an explicit consume, and its roster
    /// record states it is an agent: the row reads "Read".
    func testExplicitConsumeForATypedAgentShowsRead() throws {
        let app = open("builder", proof: true, extra: ["-RelayUITestConsumeEvidence", "-RelayUITestTypedAgent"])
        let status = app.staticTexts["Delivery status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        let read = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'Read'"), object: status)
        XCTAssertEqual(XCTWaiter.wait(for: [read], timeout: 10), .completed, "the status reads \(status.label)")
        attach(app, "read")
    }

    /// The same evidence while the builder's record states no type: not
    /// known to be an agent, so at most "Accepted".
    func testExplicitConsumeWithoutAnAgentTypeShowsAccepted() throws {
        let app = open("builder", proof: true, extra: ["-RelayUITestConsumeEvidence"])
        let status = app.staticTexts["Delivery status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        let accepted = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'Accepted'"), object: status)
        XCTAssertEqual(XCTWaiter.wait(for: [accepted], timeout: 10), .completed, "the status reads \(status.label)")
        let read = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'Read'"), object: status)
        XCTAssertEqual(XCTWaiter.wait(for: [read], timeout: 4), .timedOut)
        attach(app, "accepted-untyped")
    }

    /// The same row with no proof of the person who sent it is not looked
    /// up: it keeps the confirmed send state.
    func testAcceptedRowWithoutPersonProofStillShowsSent() throws {
        let app = open("builder")
        XCTAssertTrue(app.staticTexts["Ship it"].waitForExistence(timeout: 10))
        let status = app.staticTexts["Delivery status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertEqual(status.label, "Sent")
        // Give any lookup after the history load time to land.
        let changed = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label != 'Sent'"), object: status)
        XCTAssertEqual(XCTWaiter.wait(for: [changed], timeout: 6), .timedOut, "the status changed to \(status.label)")
        for wording in ["Delivered", "Read", "Accepted"] {
            XCTAssertFalse(app.staticTexts[wording].exists, wording)
        }
        attach(app, "sent-without-person-proof")
    }

    func testUnreadMessageShowsSent() throws {
        let app = open("reviewer")
        XCTAssertTrue(app.staticTexts["Thanks"].waitForExistence(timeout: 10))
        let status = app.staticTexts["Delivery status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        XCTAssertEqual(status.label, "Sent")
        attach(app, "sent")
    }
}
