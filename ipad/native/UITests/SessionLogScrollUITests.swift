import XCTest

/// Long native and unshared Relay logs. The server fixture updates only on an
/// explicit poll trigger, so no assertion can pass by racing a live timer.
final class SessionLogScrollUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }
    private func open(unshared: Bool) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestAgentLog", "-RelayUITestLongLog"]
        if unshared { app.launchArguments.append("-RelayUITestAgentLogUnshared") }
        app.launch()
        guard app.staticTexts["What should your agents do?"].waitForExistence(timeout: 15) else { throw XCTSkip("Requires Alpha") }
        app.buttons["Toggle navigation menu"].tap()
        app.buttons["Sessions"].firstMatch.tap()
        let builder = app.staticTexts["builder"].firstMatch
        XCTAssertTrue(builder.waitForExistence(timeout: 10))
        builder.tap()
        XCTAssertTrue(app.buttons["Session actions"].waitForExistence(timeout: 10))
        return app
    }
    private func entry(_ app: XCUIApplication, _ n: Int) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Session entry \(n)")).firstMatch
    }
    private func visible(_ element: XCUIElement) {
        let expected = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hittable == true"), object: element)
        XCTAssertEqual(XCTWaiter.wait(for: [expected], timeout: 15), .completed)
    }
    private func command(_ app: XCUIApplication, _ name: String) {
        app.buttons["Session actions"].tap()
        let button = app.buttons[name]
        XCTAssertTrue(button.waitForExistence(timeout: 5))
        button.tap()
    }
    private func count(_ thread: XCUIElement, _ expected: String) {
        let done = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS %@", expected), object: thread)
        XCTAssertEqual(XCTWaiter.wait(for: [done], timeout: 15), .completed)
    }
    private func attach(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot()); shot.name = name; shot.lifetime = .keepAlways; add(shot)
    }
    private func checkFollowing(unshared: Bool) throws {
        let app = try open(unshared: unshared)
        let thread = app.scrollViews["Conversation thread"].firstMatch
        visible(entry(app, 140))
        XCTAssertLessThanOrEqual(entry(app, 140).frame.maxY, thread.frame.maxY + 2)
        attach(app, unshared ? "Long Relay log opened at bottom" : "Long native session opened at bottom")
        command(app, "Append test entry")
        count(thread, unshared ? "relay=101" : "events=41")
        visible(entry(app, 141))
        XCTAssertLessThanOrEqual(entry(app, 141).frame.maxY, thread.frame.maxY + 2)
    }
    func testNativeOpensAtEndAfterAsyncPageAndFollowsNewEvents() throws { try checkFollowing(unshared: false) }
    func testRelayFallbackOpensAtEndAndFollowsNewMessages() throws { try checkFollowing(unshared: true) }

    private func checkReading(unshared: Bool) throws {
        let app = try open(unshared: unshared)
        let thread = app.scrollViews["Conversation thread"].firstMatch
        visible(entry(app, 140))
        thread.swipeDown(); thread.swipeDown()
        let candidates = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Session entry '")).allElementsBoundByIndex
        let chosen = try XCTUnwrap(candidates.first { $0.isHittable && $0.frame.minY > thread.frame.minY + 20 && $0.frame.maxY < thread.frame.maxY - 20 })
        let label = chosen.label
        let kept = app.staticTexts.matching(NSPredicate(format: "label == %@", label)).firstMatch
        let initialY = kept.frame.minY
        command(app, "Append test entry")
        count(thread, unshared ? "relay=101" : "events=41")
        XCTAssertTrue(kept.isHittable)
        XCTAssertEqual(kept.frame.minY, initialY, accuracy: 5, "New rows must not pull an older reader down")
        let beforePage = kept.frame.minY
        command(app, "Load test earlier")
        count(thread, unshared ? "relay=141" : "events=141")
        attach(app, unshared ? "Relay older-page position preserved" : "Native older-page position preserved")
        XCTAssertTrue(kept.isHittable)
        XCTAssertEqual(kept.frame.minY, beforePage, accuracy: 5, "Prepending must preserve the same row at the same pixel")
    }
    func testNativeReadingStaysPutOnAppendAndOlderPrepend() throws { try checkReading(unshared: false) }
    func testRelayReadingStaysPutOnAppendAndOlderPrepend() throws { try checkReading(unshared: true) }

    func testScrollToBottomButtonReturnsToNewestEntryAndFollowsAgain() throws {
        let app = try open(unshared: false)
        let thread = app.scrollViews["Conversation thread"].firstMatch
        let jump = app.buttons["Scroll to bottom"]
        let composer = app.descendants(matching: .any)["Message composer"].firstMatch
        visible(entry(app, 140))
        XCTAssertFalse(jump.exists, "Hidden at the bottom")
        thread.swipeDown(); thread.swipeDown()
        visible(jump)
        XCTAssertLessThanOrEqual(jump.frame.maxY, composer.frame.minY, "Above the composer")
        attach(app, "Scroll to bottom button")
        command(app, "Append test entry")
        count(thread, "events=41")
        XCTAssertTrue(jump.exists)
        jump.tap()
        visible(entry(app, 141))
        XCTAssertTrue(jump.waitForNonExistence(timeout: 5))
        attach(app, "Back at the newest entry")
        command(app, "Append test entry")
        count(thread, "events=42")
        visible(entry(app, 142))
        XCTAssertFalse(jump.exists)
    }
    func testScrollToBottomButtonStaysAboveTheKeyboard() throws {
        let app = try open(unshared: false)
        let thread = app.scrollViews["Conversation thread"].firstMatch
        let jump = app.buttons["Scroll to bottom"]
        let composer = app.descendants(matching: .any)["Message composer"].firstMatch
        visible(entry(app, 140))
        thread.swipeDown(); thread.swipeDown()
        visible(jump)
        let resting = jump.frame.maxY
        composer.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        visible(jump)
        XCTAssertLessThan(jump.frame.maxY, resting)
        XCTAssertLessThanOrEqual(jump.frame.maxY, composer.frame.minY)
        attach(app, "Scroll to bottom button above the keyboard")
        jump.tap()
        XCTAssertTrue(jump.waitForNonExistence(timeout: 5))
        visible(entry(app, 140))
        // The composer's own button: the navigation bar's is behind Alpha's header.
        app.buttons.matching(NSPredicate(format: "label == 'Hide keyboard' AND identifier != 'Hide keyboard navigation'"))
            .firstMatch.tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 10))
        visible(entry(app, 140))
        XCTAssertFalse(jump.exists)
    }

    func testDiagnosticReadoutHasOnlyTheFourAllowedValues() throws {
        let app = try open(unshared: false)
        visible(entry(app, 140))
        command(app, "Session diagnostics")
        let diagnostic = app.staticTexts["Session events diagnostic values"]
        XCTAssertTrue(diagnostic.waitForExistence(timeout: 5))
        XCTAssertEqual(diagnostic.label, "Workspace: 00000000-0000-4000-8000-000000000071\nSession: 00000000-0000-4000-8000-000000000072\nHTTP: 200\nDecoded events: 40")
        XCTAssertFalse(diagnostic.label.contains("Synthetic"))
        XCTAssertFalse(diagnostic.label.contains("Session entry"))
        XCTAssertFalse(diagnostic.label.contains("TOKEN_TEST_ONLY"))
        XCTAssertTrue(app.buttons["Copy diagnostics"].exists)
        attach(app, "Copyable four-field session diagnostics")
    }
}
