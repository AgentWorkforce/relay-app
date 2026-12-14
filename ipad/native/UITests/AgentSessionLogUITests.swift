import XCTest

final class AgentSessionLogUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func open(unshared: Bool) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestAgentLog"]
        if unshared { app.launchArguments.append("-RelayUITestAgentLogUnshared") }
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Alpha scheme")
        }
        app.buttons["Toggle navigation menu"].tap()
        app.buttons["Sessions"].firstMatch.tap()
        let row = app.staticTexts["builder"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        row.tap()
        XCTAssertTrue(app.buttons["Session actions"].waitForExistence(timeout: 10))
        return app
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    func testUnsharedSessionShowsPeerRelayHistoryActivityAndLiveUpdates() throws {
        let app = try open(unshared: true)
        XCTAssertTrue(app.staticTexts["I checked the lock behavior."].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Please check the deployment receipts."].exists)
        XCTAssertFalse(app.staticTexts["No messages yet. Send one to keep this agent moving."].exists)
        XCTAssertFalse(app.buttons["Collapse agent overview"].exists)
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "Session log coverage").firstMatch.exists)
        attach(app, "Unshared session — Relay messages and real activity")
        XCTAssertTrue(app.staticTexts["The latest receipt arrived."].waitForExistence(timeout: 20))
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == 'I checked the lock behavior.'")).count, 1)
        attach(app, "Live Relay message synced without a user DM")
        app.buttons["Session actions"].tap()
        XCTAssertTrue(app.buttons["Summary"].waitForExistence(timeout: 5))
        attach(app, "Session actions")
        app.buttons["Summary"].tap()
        XCTAssertTrue(app.navigationBars["Summary"].waitForExistence(timeout: 5))
        app.buttons["Done"].tap()
        XCTAssertTrue(app.textFields["Message composer"].waitForExistence(timeout: 5))
    }

    func testSharedTranscriptKeepsPromptsRepliesAndExpandableToolOutput() throws {
        let app = try open(unshared: false)
        let thread = app.scrollViews["Conversation thread"].firstMatch
        let group = app.buttons.matching(identifier: "Session activity group").firstMatch
        for _ in 0..<10 {
            if group.isHittable { break }
            thread.swipeDown()
        }
        XCTAssertTrue(group.isHittable)
        group.tap()
        let line = app.buttons.matching(identifier: "Session activity line").firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: 5))
        line.tap()
        let output = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'make release'")).firstMatch
        XCTAssertTrue(output.waitForExistence(timeout: 5))
        attach(app, "Shared transcript — native tool activity and output")
    }
}
