import XCTest

final class AlphaShellUITests: XCTestCase {
    func testDrawerNavigationAndRequestDraft() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        XCTAssertTrue(app.textFields["Ask Relay"].exists)
        attach(app, name: "Orchestrator")
        app.buttons["Summarize today"].tap()
        XCTAssertTrue(app.staticTexts["Summarize today's work across my agents."].waitForExistence(timeout: 5))
        let recipient = app.textFields["Agent name or Relay address"]
        recipient.tap()
        recipient.typeText("reviewer")
        app.buttons["Open conversation"].tap()
        let composer = app.textFields["Message composer"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        XCTAssertEqual(composer.value as? String, "Summarize today's work across my agents.")
        XCTAssertTrue(app.buttons["Toggle navigation menu"].exists)
        openDrawer(app)
        app.buttons["Orchestrator"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["What should your agents do?"].waitForExistence(timeout: 5))
        openDrawer(app)
        attach(app, name: "Navigation drawer")
        app.buttons["Inbox"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Inbox"].firstMatch.waitForExistence(timeout: 5))
        openDrawer(app)
        app.buttons["Sessions"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Sessions"].firstMatch.waitForExistence(timeout: 5))
        openDrawer(app)
        app.buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Reconnect"].waitForExistence(timeout: 5))
    }

    func testSessionsFiltersAndChatNavigation() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        openDrawer(app)
        app.buttons["Sessions"].firstMatch.tap()
        let filters = app.buttons["Session filters"]
        XCTAssertTrue(filters.waitForExistence(timeout: 10))
        filters.tap()
        XCTAssertTrue(app.staticTexts["Group by"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Initiative"].exists)
        XCTAssertTrue(app.buttons["All machines"].exists)
        app.buttons["Date"].tap()
        XCTAssertTrue(app.textFields["Search"].waitForExistence(timeout: 5))
        attach(app, name: "Sessions")
        let reviewer = app.staticTexts["reviewer"].firstMatch
        XCTAssertTrue(reviewer.waitForExistence(timeout: 10))
        reviewer.tap()
        XCTAssertTrue(app.textFields["Message composer"].waitForExistence(timeout: 10))
    }

    private func attach(_ app: XCUIApplication, name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func openDrawer(_ app: XCUIApplication) {
        if !app.buttons["Orchestrator"].firstMatch.isHittable {
            app.buttons["Toggle navigation menu"].tap()
        }
    }
}
