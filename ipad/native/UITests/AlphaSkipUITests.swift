import XCTest

/// Home asks Skip in place, as the prototype's home chat does. Synthetic fixture:
/// a scripted Skip lead and Owner Inbox; no account, network or real decision.
final class AlphaSkipUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func launch(_ extra: [String] = []) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestSkip",
                               "-relay.ownerInboxHintDismissed", "YES"] + extra
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        return app
    }
    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
    /// The "Checking…" line, found with its words in one query: it goes as soon as the reply comes.
    private func checking(_ app: XCUIApplication, _ text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "identifier == 'Skip checking' AND label CONTAINS %@", text)).firstMatch
    }
    private func wait(_ element: XCUIElement, label text: String, timeout: TimeInterval = 15) {
        let expected = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", text), object: element)
        XCTAssertEqual(XCTWaiter.wait(for: [expected], timeout: timeout), .completed, "\(text) not in \(element.debugDescription)")
    }
    private func attach(_ app: XCUIApplication, _ name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
    private func assertNoComposeSheet(_ app: XCUIApplication) {
        XCTAssertFalse(app.textFields["Agent name or Relay address"].exists)
        XCTAssertFalse(app.navigationBars["New message"].exists)
    }

    func testSummarizeTodayAnswersInPlaceWithCheckingThenTheReply() throws {
        let app = try launch()
        attach(app, "01-skip-home")
        app.buttons["Summarize today"].tap()
        XCTAssertTrue(app.staticTexts["What did the agents get done today?"].waitForExistence(timeout: 5))
        XCTAssertTrue(checking(app, "Checking").waitForExistence(timeout: 5))
        attach(app, "02-skip-checking")
        assertNoComposeSheet(app)
        let reply = element(app, "Skip reply")
        XCTAssertTrue(reply.waitForExistence(timeout: 15))
        wait(reply, label: "builder's build passed")
        XCTAssertFalse(reply.label.contains("SKIP_APP_TASK"))
        XCTAssertFalse(element(app, "Skip checking").exists)
        wait(element(app, "Skip fixture report"), label: "skipAsked=1 last=What did the agents get done today?")
        // The follow-up, as under the prototype's latest answer.
        XCTAssertTrue(app.buttons["Who's waiting for me?"].exists)
        assertNoComposeSheet(app)
        attach(app, "03-skip-reply-today")
    }

    func testWhosWaitingLinksRequestsOpensTheInboxAndBackKeepsTheThread() throws {
        let app = try launch(["-RelayUITestOwnerApprovals", "-RelayUITestUndoSeconds", "4"])
        let field = app.textFields["Ask Relay"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("Who's waiting for me?")
        app.buttons["Ask Skip"].tap()
        XCTAssertTrue(checking(app, "open request").waitForExistence(timeout: 5))
        let reply = element(app, "Skip reply")
        XCTAssertTrue(reply.waitForExistence(timeout: 15))
        wait(reply, label: "planner wants to merge demo/repo#12")
        let approval = element(app, "Skip linked request apq_fixtureapproval")
        XCTAssertTrue(approval.waitForExistence(timeout: 5))
        XCTAssertTrue(element(app, "Skip linked request huq_fixturequestion").exists)
        let openInbox = element(app, "Skip open Inbox")
        XCTAssertTrue(openInbox.exists)
        XCTAssertTrue(app.buttons["Summarize today"].exists, "the follow-up after a waiting answer")
        attach(app, "04-skip-reply-waiting-linked")

        // Open Inbox, then Back: the same thread, not a fresh Home.
        openInbox.tap()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].waitForExistence(timeout: 10))
        let back = app.buttons["Back to Skip"]
        XCTAssertTrue(back.waitForExistence(timeout: 5))
        attach(app, "05-skip-open-inbox")
        back.tap()
        XCTAssertTrue(element(app, "Skip reply").waitForExistence(timeout: 5))
        wait(element(app, "Skip reply"), label: "planner wants to merge")
        XCTAssertTrue(app.staticTexts["Who's waiting for me?"].exists)
        XCTAssertFalse(app.staticTexts["What should your agents do?"].exists)
        attach(app, "06-skip-back-in-thread")

        // A linked request opens the Inbox too, and Back comes back again.
        element(app, "Skip linked request apq_fixtureapproval").tap()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 10))
        app.buttons["Back to Skip"].tap()
        XCTAssertTrue(element(app, "Skip linked request apq_fixtureapproval").waitForExistence(timeout: 5))
        XCTAssertEqual(element(app, "Skip fixture report").label.contains("skipAsked=1"), true)

        // Nothing in the thread decided anything; the Inbox's swipes are untouched.
        app.buttons["Toggle navigation menu"].tap()
        let inbox = app.buttons["Inbox"].firstMatch
        XCTAssertTrue(inbox.waitForExistence(timeout: 5))
        inbox.tap()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["Back to Skip"].exists, "the drawer's Inbox is not Skip's")
        wait(element(app, "Owner approval fixture report"), label: "prepares=0 confirms=0")

        // New chat, in the header, clears the thread.
        app.buttons["New chat"].firstMatch.tap()
        XCTAssertTrue(app.staticTexts["What should your agents do?"].waitForExistence(timeout: 5))
        XCTAssertFalse(element(app, "Skip reply").exists)
    }

    func testWithoutSkipTheThreadSaysSoAndOpensNoComposeSheet() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset"]
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else {
            throw XCTSkip("Requires the Staging Alpha scheme")
        }
        app.buttons["Find overlaps"].tap()
        let problem = element(app, "Skip problem")
        XCTAssertTrue(problem.waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Skip isn't running in this workspace, so your question wasn't sent."].exists)
        XCTAssertTrue(app.buttons["Try again"].exists)
        assertNoComposeSheet(app)
        attach(app, "07-skip-unavailable")
    }

    func testNoReplyInTimeOffersCheckAgain() throws {
        let app = try launch(["-RelayUITestSkipSilent", "-RelayUITestSkipWaitSeconds", "3"])
        app.buttons["Check other machines"].tap()
        let problem = element(app, "Skip problem")
        XCTAssertTrue(problem.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Skip hasn't answered yet."].exists)
        XCTAssertTrue(app.buttons["Check again"].exists)
        wait(element(app, "Skip fixture report"), label: "skipAsked=1")
        app.buttons["Check again"].tap()
        XCTAssertTrue(app.staticTexts["Skip hasn't answered yet."].waitForExistence(timeout: 15))
        wait(element(app, "Skip fixture report"), label: "skipAsked=1")
    }
}
