import XCTest

/// Synthetic v1 server cards. No owner account, APNs registration or real decision.
final class OwnerApprovalUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }
    private func open(_ extra: [String] = [], undo: Int = 4, first: String = "Merge · demo/repo#12", peek: Bool = false) throws -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestOwnerApprovals",
                               "-RelayUITestUndoSeconds", "\(undo)", "-relay.ownerInboxHintDismissed", peek ? "NO" : "YES"] + extra
        app.launch()
        guard app.buttons["Toggle navigation menu"].waitForExistence(timeout: 5)
                || app.navigationBars["Inbox"].exists else {
            throw XCTSkip("Requires the Staging Alpha shell")
        }
        let entry = app.buttons["Inbox"].firstMatch
        if !entry.waitForExistence(timeout: 3) {
            app.buttons["Toggle navigation menu"].tap()
        }
        XCTAssertTrue(entry.waitForExistence(timeout: 5))
        entry.tap()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts[first].waitForExistence(timeout: 10))
        return app
    }
    /// A fresh install asks about notifications on launch. Until that is answered the
    /// app is inactive, and an inactive app keeps no Inbox data.
    private func answerNotificationPrompt() {
        let allow = XCUIApplication(bundleIdentifier: "com.apple.springboard").alerts.buttons["Allow"]
        if allow.waitForExistence(timeout: 3) { allow.tap() }
    }
    private func element(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }
    private func report(_ app: XCUIApplication, contains text: String) {
        let value = element(app, "Owner approval fixture report")
        let expected = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label CONTAINS %@", text), object: value)
        XCTAssertEqual(XCTWaiter.wait(for: [expected], timeout: 10), .completed, app.debugDescription)
    }
    private func attach(_ app: XCUIApplication, _ name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
        let tree = XCTAttachment(string: app.debugDescription)
        tree.name = name + "-accessibility"
        tree.lifetime = .keepAlways
        add(tree)
    }
    private func swipe(_ app: XCUIApplication, approve: Bool, _ id: String = "apq_fixtureapproval", share: Double = 0.9, capture: String? = nil) {
        let row = element(app, "Owner request " + id)
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        let from = approve ? 0.05 : 0.95
        let start = row.coordinate(withNormalizedOffset: CGVector(dx: from, dy: 0.45))
        let end = row.coordinate(withNormalizedOffset: CGVector(dx: approve ? from + share : from - share, dy: 0.45))
        guard let capture else { return start.press(forDuration: 0.05, thenDragTo: end) }
        // Photograph the card from another thread while the finger is still down.
        let taken = expectation(description: capture)
        DispatchQueue.global().asyncAfter(deadline: .now() + 2.5) {
            let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            shot.name = capture
            shot.lifetime = .keepAlways
            DispatchQueue.main.async { self.add(shot); taken.fulfill() }
        }
        start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .default, thenHoldForDuration: 3.5)
        wait(for: [taken], timeout: 15)
    }
    private static let yesNo = "Build 70 passed its checks. Should I tidy up the old screenshots?"
    private func openSwipes(undo: Int = 4, peek: Bool = false) throws -> XCUIApplication {
        try open(["-RelayUITestOwnerSwipe"], undo: undo, first: Self.yesNo, peek: peek)
    }
    private func scroll(_ app: XCUIApplication, to element: XCUIElement) {
        for _ in 0..<8 where !element.exists || !element.isHittable { app.swipeUp(velocity: .slow) }
        XCTAssertTrue(element.isHittable)
    }

    func testYesNoQuestionSwipesRightForYesAndIsSentAfterTheUndoWindow() throws {
        let app = try openSwipes(undo: 6)
        attach(app, "rest")
        swipe(app, approve: true, "huq_fixtureyesno")
        XCTAssertTrue(app.staticTexts["Answered Yes"].waitForExistence(timeout: 5))
        attach(app, "undo-toast-yes")
        XCTAssertFalse(app.buttons["Review"].exists)
        XCTAssertTrue(app.staticTexts["Decision confirmed: answered."].waitForExistence(timeout: 15))
        report(app, contains: "prepares=1 confirms=1")
        XCTAssertFalse(app.keyboards.firstMatch.exists)
    }
    func testLeftSwipeAnswersNoAndUndoBringsTheCardBack() throws {
        let app = try openSwipes(undo: 15)
        swipe(app, approve: false, "huq_fixtureyesno")
        XCTAssertTrue(app.staticTexts["Answered No"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.staticTexts[Self.yesNo].exists && element(app, "Owner request huq_fixtureyesno").exists)
        app.buttons["Undo"].tap()
        XCTAssertTrue(element(app, "Owner request huq_fixtureyesno").waitForExistence(timeout: 5))
        report(app, contains: "confirms=0")
    }
    func testShortSwipeSpringsBackAndOpensNothing() throws {
        let app = try openSwipes()
        swipe(app, approve: true, "huq_fixtureyesno", share: 0.3)
        swipe(app, approve: false, "huq_fixtureyesno", share: 0.3)
        XCTAssertTrue(element(app, "Owner request huq_fixtureyesno").exists)
        XCTAssertFalse(app.buttons["Undo"].exists)
        XCTAssertFalse(app.navigationBars["Request details"].exists)
        report(app, contains: "prepares=0 confirms=0")
    }
    func testSwipeStatesAreVisibleUnderTheFinger() throws {
        let app = try openSwipes()
        swipe(app, approve: true, "huq_fixtureyesno", share: 0.35, capture: "swiping-right-yes")
        swipe(app, approve: false, "huq_fixtureyesno", share: 0.35, capture: "swiping-left-no")
        swipe(app, approve: true, "apq_fixturererun", share: 0.35, capture: "swiping-right-approve")
        swipe(app, approve: false, "apq_fixturererun", share: 0.35, capture: "swiping-left-deny")
        report(app, contains: "prepares=0 confirms=0")
    }
    func testButtonsAnswerWithoutSwipingOrTyping() throws {
        let app = try openSwipes(undo: 1)
        app.buttons["Answer yes"].firstMatch.tap()
        report(app, contains: "confirms=1")
        let approve = app.buttons["Queue approval"].firstMatch
        XCTAssertTrue(approve.waitForExistence(timeout: 5))
        approve.tap()
        report(app, contains: "confirms=2")
        XCTAssertFalse(app.keyboards.firstMatch.exists)
    }
    func testTwoOptionQuestionSwipesWithItsOwnWords() throws {
        let app = try openSwipes(undo: 5)
        let card = element(app, "Owner request huq_fixturechoice")
        for _ in 0..<6 where !card.exists || card.frame.maxY > app.frame.height - 60 { app.swipeUp(velocity: .slow) }
        attach(app, "yes-no-options-card")
        swipe(app, approve: true, "huq_fixturechoice")
        XCTAssertTrue(app.staticTexts["Answered Yes"].waitForExistence(timeout: 5))
        report(app, contains: "prepares=1 confirms=1")
    }
    func testUnclearQuestionOffersButtonsAndText() throws {
        let app = try openSwipes(undo: 1)
        let answer = app.buttons["Answer"].firstMatch
        scroll(app, to: answer)
        answer.tap()
        XCTAssertTrue(app.buttons["Answer sheet yes"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Answer sheet no"].exists)
        XCTAssertTrue(element(app, "Owner question answer").exists)
        attach(app, "fallback-buttons-and-text")
        app.buttons["Answer sheet no"].tap()
        report(app, contains: "confirms=1")
    }
    func testTappingAYesNoCardOpensDetailsWithButtonsAndNoField() throws {
        let app = try openSwipes(undo: 1)
        app.buttons["Owner request details huq_fixtureyesno"].tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        let yes = app.buttons["Answer sheet yes"]
        XCTAssertTrue(yes.waitForExistence(timeout: 5))
        XCTAssertFalse(element(app, "Owner question answer").exists)
        attach(app, "yes-no-details")
        yes.tap()
        report(app, contains: "confirms=1")
    }
    func testGatedSwipeStopsAtTheConfirmStep() throws {
        let app = try open(undo: 1)
        swipe(app, approve: true)
        XCTAssertTrue(app.staticTexts["Approval queued"].waitForExistence(timeout: 5))
        sleep(3)
        report(app, contains: "prepares=1 confirms=0")
        attach(app, "gated-queued")
        app.buttons["Review"].tap()
        XCTAssertTrue(app.buttons["Confirm owner decision"].waitForExistence(timeout: 10))
        attach(app, "gated-confirm")
    }
    func testPeekShowsBothSidesWithoutDeciding() throws {
        let app = try openSwipes(peek: true)
        sleep(3)
        XCTAssertTrue(element(app, "Owner request huq_fixtureyesno").exists)
        report(app, contains: "prepares=0 confirms=0")
    }
    private func confirm(_ app: XCUIApplication) {
        let review = app.buttons["Review"]
        XCTAssertTrue(review.waitForExistence(timeout: 10))
        review.tap()
        let button = app.buttons["Confirm owner decision"]
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        if !button.isHittable { app.swipeUp() }
        button.tap()
    }
    func testRightSwipeOnlyQueuesThenExplicitTapApproves() throws {
        let app = try open()
        attach(app, "pending-owner-inbox")
        swipe(app, approve: true)
        XCTAssertTrue(app.buttons["Undo"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["Confirm owner decision"].exists)
        attach(app, "queued-approval-toast")
        // Undo cancels the queued capability, without sending a decision.
        app.buttons["Undo"].tap()
        report(app, contains: "confirms=0")
        XCTAssertTrue(app.navigationBars["Inbox"].exists, "Undo must keep the current destination while the shared Inbox updates")
        XCTAssertFalse(app.navigationBars["Request details"].exists, "A swipe must not also open the detail button beneath it")
        XCTAssertFalse(app.staticTexts["What should your agents do?"].exists)
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].exists)
        app.buttons["Queue approval"].firstMatch.tap()
        confirm(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
        attach(app, "confirmed-approval")
    }
    func testLeftSwipeQueuesDenialUntilExplicitConfirmation() throws {
        let app = try open()
        swipe(app, approve: false)
        XCTAssertTrue(app.staticTexts["Denial queued"].waitForExistence(timeout: 10))
        attach(app, "queued-denial-toast")
        confirm(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: denied."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }
    func testConflictRefetchesPendingRequestAndNeedsNewCard() throws {
        let app = try open(["-RelayUITestOwnerApprovalConflict"])
        app.buttons["Queue approval"].firstMatch.tap()
        confirm(app)
        XCTAssertTrue(app.staticTexts["This card changed or expired. Refresh and review it again."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].exists)
        report(app, contains: "confirms=1")
        app.buttons["Queue approval"].firstMatch.tap()
        confirm(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 10))
        report(app, contains: "prepares=2 confirms=2")
    }
    func testLostCommitResponseReadsStateAndNeverReposts() throws {
        let app = try open(["-RelayUITestOwnerApprovalResponseLost"])
        app.buttons["Queue approval"].firstMatch.tap()
        confirm(app)
        XCTAssertTrue(app.staticTexts["Request is now approved."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
        attach(app, "response-loss-reconciled")
    }
    func testFreeAnswerIsSentAfterTheUndoWindow() throws {
        let app = try open()
        let answer = app.buttons["Answer"]
        if !answer.isHittable { app.swipeUp() }
        answer.tap()
        let field = element(app, "Owner question answer")
        if !field.isHittable { app.swipeUp() }
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap()
        app.typeText("Thursday")
        if app.buttons["Hide keyboard"].exists { app.buttons["Hide keyboard"].tap() }
        app.buttons["Queue answer"].tap()
        XCTAssertTrue(app.staticTexts["Answered"].waitForExistence(timeout: 10))
        attach(app, "queued-answer-toast")
        XCTAssertTrue(app.staticTexts["Decision confirmed: answered."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }
    func testStructuredChoiceIsSentAfterTheUndoWindow() throws {
        let app = try open(["-RelayUITestOwnerChoice"])
        let answer = app.buttons["Answer"]
        if !answer.isHittable { app.swipeUp() }
        answer.tap()
        let choice = app.buttons["Owner choice friday"]
        XCTAssertTrue(choice.waitForExistence(timeout: 10))
        choice.tap()
        XCTAssertTrue(app.staticTexts["Answered"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Friday"].exists)
        XCTAssertTrue(app.staticTexts["Decision confirmed: answered."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }

    func testDetailReReadsConditionsAndQueuesApprovalForExplicitConfirmation() throws {
        let app = try open()
        app.buttons["Owner request details apq_fixtureapproval"].tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        let approve = app.buttons["Queue detail approve"]
        XCTAssertTrue(approve.waitForExistence(timeout: 10))
        if !approve.isHittable { app.swipeUp() }
        attach(app, "approval-detail")
        approve.tap()
        report(app, contains: "confirms=0")
        confirm(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }
    func testDetailDenialStillNeedsExplicitConfirmation() throws {
        let app = try open()
        app.buttons["Owner request details apq_fixtureapproval"].tap()
        let deny = app.buttons["Queue detail deny"]
        XCTAssertTrue(deny.waitForExistence(timeout: 10))
        if !deny.isHittable { app.swipeUp() }
        deny.tap()
        report(app, contains: "confirms=0")
        confirm(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: denied."].waitForExistence(timeout: 10))
    }
    func testGenericPushTapOpensCanonicalInboxWithoutDeciding() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestOwnerApprovals", "-RelayUITestOwnerPush"]
        app.launch()
        answerNotificationPrompt()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].waitForExistence(timeout: 10))
        report(app, contains: "prepares=0 confirms=0")
        attach(app, "approval-push-inbox")
    }
    func testAuthRefusalShowsUnavailableRatherThanEmptyInbox() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestOwnerApprovals", "-RelayUITestOwnerPush", "-RelayUITestOwnerApprovalForbidden"]
        app.launch()
        answerNotificationPrompt()
        XCTAssertTrue(app.navigationBars["Inbox"].waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["Sign in again with your own account to review approvals."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Your inbox is unavailable"].exists)
        XCTAssertFalse(app.staticTexts["Nothing needs you right now"].exists)
        XCTAssertFalse(app.buttons["Queue approval"].exists)
        report(app, contains: "prepares=0 confirms=0")
    }

    /// Opt-in real staging canary. A person approves the displayed device code
    /// in their own browser; this test never substitutes a bearer or approval.
    func testLiveStagingSignIn() throws {
        guard ProcessInfo.processInfo.environment["RELAY_LIVE_SIGN_IN"] == "1" else {
            throw XCTSkip("Opt-in staging canary requires browser approval")
        }
        let app = XCUIApplication()
        app.launchArguments = []
        app.launch()
        let signIn = app.buttons["Sign in"]
        XCTAssertTrue(signIn.waitForExistence(timeout: 15), "Use a signed-out staging simulator")
        signIn.tap()
        XCTAssertTrue(app.buttons["Continue sign-in"].waitForExistence(timeout: 25))
        let code = app.staticTexts["Cloud sign-in code"]
        XCTAssertTrue(code.waitForExistence(timeout: 5))
        // Private simulator evidence for the person coordinating browser approval.
        // The code is never written to the test log or Relay messages.
        let directory = try FileManager.default.url(for: .documentDirectory, in: .userDomainMask,
                                                     appropriateFor: nil, create: true)
        let receipt = directory.appendingPathComponent("staging-sign-in-user-code.txt")
        try code.label.write(to: receipt, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: receipt) }
        XCTAssertFalse(app.alerts["Cloud returned an invalid sign-in link"].exists)
        app.buttons["Continue sign-in"].tap()
        let system = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        let consent = system.alerts.buttons["Continue"]
        if consent.waitForExistence(timeout: 5) { consent.tap() }
        XCTAssertTrue(app.buttons["Toggle navigation menu"].waitForExistence(timeout: 300),
                      "A person must approve the code in the staging browser")
        XCTAssertTrue(app.staticTexts["What should your agents do?"].waitForExistence(timeout: 10))
    }

}
