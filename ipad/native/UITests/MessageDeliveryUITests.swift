import XCTest

final class MessageDeliveryUITests: XCTestCase {
    private func open(_ name: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"]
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
    /// agent ID. The app holds no proof of the immutable person who sent the
    /// message, so it does not look it up: the row keeps the confirmed send
    /// state and never says Delivered or Read.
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
