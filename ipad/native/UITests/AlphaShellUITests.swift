import XCTest

final class AlphaShellUITests: XCTestCase {
    func testNativeSignInKeepsAllFourTabsLive() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset",
                               "-RelayUITestNativeFullSession", "-RelayUITestOwnerApprovals"]
        app.launch()
        let receipt = app.staticTexts["Native session bootstrap"]
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 20) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        XCTAssertTrue(receipt.exists)
        XCTAssertTrue(receipt.label.contains("start token whoami resolve messaging"), receipt.label)
        XCTAssertTrue(receipt.label.contains("kind=ios_native paired=true"), receipt.label)
        for destination in ["Orchestrator", "Sessions", "Inbox", "Settings", "Orchestrator"] {
            openDrawer(app)
            app.buttons[destination].firstMatch.tap()
            switch destination {
            case "Orchestrator":
                XCTAssertTrue(app.staticTexts["What should your agents do?"].waitForExistence(timeout: 5))
                XCTAssertTrue(app.textFields["Ask Relay"].exists)
            case "Sessions":
                XCTAssertTrue(app.buttons["Session filters"].waitForExistence(timeout: 5))
            case "Inbox":
                XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "Owner request apq_fixtureapproval").firstMatch.waitForExistence(timeout: 5))
            default:
                XCTAssertTrue(app.staticTexts["Settings profile name"].waitForExistence(timeout: 5))
            }
            XCTAssertFalse(app.staticTexts["Owner Inbox access"].exists)
            attach(app, name: "Native sign-in - " + destination)
        }
    }

    func testInboxProseHasShortHeadlineAndReadableParagraphs() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset",
                               "-RelayUITestNativeFullSession", "-RelayUITestOwnerApprovals", "-RelayUITestOwnerProse"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 20) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        openDrawer(app)
        app.buttons["Inbox"].firstMatch.tap()
        let headline = app.staticTexts["Owner prompt headline huq_fixturequestion"]
        let body = app.staticTexts["Owner prompt body huq_fixturequestion"]
        XCTAssertTrue(headline.waitForExistence(timeout: 10))
        XCTAssertEqual(headline.label, "Can we use the staging upload path?")
        XCTAssertTrue(body.exists)
        XCTAssertEqual(body.label, "Keep the existing checks.\n- Preserve the reviewed SHA.\n- Use internal testers only.")
        XCTAssertFalse(body.label.contains(#"\u{000A}"#))
        XCTAssertFalse(body.label.contains(#"\n"#))
        attach(app, name: "Inbox readable paragraphs")
    }

    func testOrchestratorPromptAndComposerRunWorkspaceInference() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestNativeFullSession"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 20) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        app.buttons["Find overlaps"].tap()
        XCTAssertTrue(app.staticTexts["Workspace inference received 1 turns with fleet context."].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Find overlapping work across my agents."].exists)
        XCTAssertTrue(app.staticTexts["Remote machine work"].exists)
        XCTAssertFalse(app.textFields["Agent name or Relay address"].exists)
        let composer = app.textFields["Ask Relay"]
        composer.tap()
        composer.typeText("Which should go first?")
        app.buttons["Ask Relay"].tap()
        XCTAssertTrue(app.staticTexts["Workspace inference received 3 turns with fleet context."].waitForExistence(timeout: 15))
        attach(app, name: "Orchestrator workspace inference")
        openDrawer(app)
        app.buttons["Sessions"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Session filters"].waitForExistence(timeout: 5))
        openDrawer(app)
        app.buttons["Orchestrator"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Workspace inference received 3 turns with fleet context."].waitForExistence(timeout: 5))
    }

    func testOrchestratorAuthorizationFailureStaysInConversation() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestNativeFullSession",
                               "-RelayUITestOrchestratorDenied"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 20) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        app.buttons["Summarize today"].tap()
        XCTAssertTrue(app.staticTexts["Orchestrator error"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Orchestrator error"].label.contains("Sign in again"))
        XCTAssertTrue(app.buttons["Try again"].exists)
        XCTAssertFalse(app.textFields["Agent name or Relay address"].exists)
        attach(app, name: "Orchestrator inference denied")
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

    func testSessionMentionSearchAcrossMachinesAndDateFallback() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestSessionSearch"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        openDrawer(app)
        app.buttons["Sessions"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Showing sessions by date."].waitForExistence(timeout: 10))
        XCTAssertFalse(app.staticTexts["Initiative grouping is unavailable."].exists)
        app.buttons["Session filters"].tap()
        XCTAssertTrue(app.buttons["Date"].isSelected)
        XCTAssertFalse(app.buttons["Initiative"].isEnabled)
        app.buttons["All machines"].tap()
        let search = app.textFields["Search"]
        search.tap()
        search.typeText("@FIX-OWNER")
        XCTAssertTrue(app.staticTexts["fix-owner-approval-attest"].firstMatch.waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts["reviewer"].exists)
        XCTAssertFalse(app.staticTexts["No sessions"].exists)
        search.typeText("\n")
        attach(app, name: "Agent mention search across machines with Date fallback")
        app.buttons["Clear search"].tap()
        search.tap()
        search.typeText("@approval-attest")
        XCTAssertTrue(app.staticTexts["fix-owner-approval-attest"].firstMatch.waitForExistence(timeout: 5))
    }

    func testSettingsAccountActionsAndLogOut() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        openDrawer(app)
        app.buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["Settings profile name"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Workspace"].exists)
        XCTAssertTrue(app.staticTexts["UI Test"].isHittable)
        let photo = app.descendants(matching: .any).matching(identifier: "Settings profile photo").firstMatch
        XCTAssertGreaterThanOrEqual(photo.frame.minY, app.buttons["Toggle navigation menu"].frame.maxY)
        XCTAssertEqual(photo.frame.height, 88, accuracy: 1)
        app.buttons["Teammates"].tap()
        XCTAssertTrue(app.navigationBars["Teammates"].waitForExistence(timeout: 5))
        app.buttons["Close"].tap()
        XCTAssertEqual(app.switches.count, 0)
        for label in ["When an agent needs you", "When an agent finishes", "Messages from teammates",
                      "Teammates can start agents", "Share sessions", "Share usage reports", "Edit profile"] {
            XCTAssertFalse(app.descendants(matching: .any).matching(identifier: label).firstMatch.exists, label)
        }
        attach(app, name: "Settings profile and Account")
        app.swipeUp()
        attach(app, name: "Settings preferences")
        for _ in 0..<8 where !app.buttons["Log out"].isHittable { app.swipeUp() }
        XCTAssertTrue(app.buttons["Reconnect"].exists)
        XCTAssertTrue(app.buttons["Delete account"].exists)
        XCTAssertTrue(app.staticTexts["1.1 (83)"].isHittable)
        XCTAssertTrue(app.staticTexts["Staging Alpha"].isHittable)
        attach(app, name: "Settings About and account actions")
        app.buttons["Log out"].tap()
        let alert = app.alerts["Log out?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        alert.buttons["Cancel"].tap()
        XCTAssertTrue(app.buttons["Log out"].waitForExistence(timeout: 5))
        app.buttons["Log out"].tap()
        let confirmation = app.alerts["Log out?"].buttons["Log out"]
        XCTAssertTrue(confirmation.waitForExistence(timeout: 5))
        confirmation.tap()
        XCTAssertTrue(app.buttons["Sign in"].waitForExistence(timeout: 15))
    }

    private func attach(_ app: XCUIApplication, name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func openDrawer(_ app: XCUIApplication) {
        if app.buttons["Back to Sessions"].exists { app.buttons["Back to Sessions"].tap() }
        if !app.buttons["Orchestrator"].firstMatch.isHittable {
            app.buttons["Toggle navigation menu"].tap()
        }
    }
}
