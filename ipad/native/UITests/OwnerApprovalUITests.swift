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
        // Photograph the card from another thread while the finger is still down. How long
        // the touch takes to start varies, so take several.
        let taken = expectation(description: capture)
        taken.expectedFulfillmentCount = 6
        DispatchQueue.global().async {
            for index in 1...6 {
                Thread.sleep(forTimeInterval: 0.7)
                let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
                shot.name = "\(capture)-\(index)"
                shot.lifetime = .keepAlways
                DispatchQueue.main.async { self.add(shot); taken.fulfill() }
            }
        }
        start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .default, thenHoldForDuration: 3.5)
        wait(for: [taken], timeout: 15)
    }
    private static let yesNo = "Build 70 passed its checks. Should I tidy up the old screenshots?"
    private func openSwipes(undo: Int = 4, peek: Bool = false) throws -> XCUIApplication {
        try open(["-RelayUITestOwnerSwipe"], undo: undo, first: Self.yesNo, peek: peek)
    }
    private func scroll(_ app: XCUIApplication, to element: XCUIElement) {
        // Short steps, and back up when one went past: how far a flick travels differs by iOS version.
        for _ in 0..<24 where !element.exists || !element.isHittable {
            let up = element.exists && element.frame.midY < app.frame.midY
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: up ? 0.4 : 0.65))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: up ? 0.65 : 0.4)),
                       withVelocity: .default, thenHoldForDuration: 0.2)
        }
        XCTAssertTrue(element.exists && element.isHittable, app.debugDescription)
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
    /// A button moves with its card, so the finger is still on it when the swipe ends.
    func testSwipeStartingOnTheOppositeButtonFollowsTheSwipe() throws {
        let app = try openSwipes(undo: 8)
        for (from, to, outcome) in [(0.2, 0.8, "Answered Yes"), (0.8, 0.2, "Answered No")] {
            let row = element(app, "Owner request huq_fixtureyesno")
            XCTAssertTrue(row.waitForExistence(timeout: 5))
            row.coordinate(withNormalizedOffset: CGVector(dx: from, dy: 0.82))
                .press(forDuration: 0.05, thenDragTo: row.coordinate(withNormalizedOffset: CGVector(dx: to, dy: 0.82)),
                       withVelocity: .default, thenHoldForDuration: 1)
            XCTAssertTrue(app.staticTexts[outcome].waitForExistence(timeout: 5), outcome)
            app.buttons["Undo"].tap()
        }
        // The Why button moves with the card too.
        swipeFromWhy(app)
        // Short of the threshold, the card springs back and the button stays quiet.
        let row = element(app, "Owner request huq_fixtureyesno")
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.82))
            .press(forDuration: 0.05, thenDragTo: row.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.82)),
                   withVelocity: .default, thenHoldForDuration: 1)
        sleep(1)
        XCTAssertFalse(app.buttons["Undo"].exists)
        XCTAssertTrue(row.exists)
        report(app, contains: "confirms=0")
    }
    private func swipeFromWhy(_ app: XCUIApplication) {
        let why = app.buttons["Owner request why huq_fixtureyesno"]
        XCTAssertTrue(why.waitForExistence(timeout: 5))
        let start = why.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 230, dy: 0)), withVelocity: .default, thenHoldForDuration: 1)
        XCTAssertTrue(app.staticTexts["Answered Yes"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.navigationBars["Why planner is asking"].exists)
        app.buttons["Undo"].tap()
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
    /// Every card can be swiped, and a drag up or down that starts on one still scrolls.
    func testDraggingUpOnACardScrollsTheList() throws {
        let app = try openSwipes()
        let row = element(app, "Owner request huq_fixtureyesno")
        let before = row.frame.minY
        row.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: row.coordinate(withNormalizedOffset: CGVector(dx: 0.55, dy: -0.1)),
                   withVelocity: .default, thenHoldForDuration: 0.5)
        XCTAssertTrue(!row.exists || row.frame.minY < before - 60, "\(before) -> \(row.frame.minY)")
        XCTAssertFalse(app.buttons["Undo"].exists)
        report(app, contains: "prepares=0 confirms=0")
    }
    func testUnclearQuestionOffersButtonsAndText() throws {
        let app = try openSwipes(undo: 1)
        let answer = element(app, "Owner request huq_fixtureunsure").buttons["Answer"]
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
    // Build 81: a swipe on a merge, deploy or other "gated" card opened a "Queued decision"
    // sheet that asked to confirm again. The swipe is the decision; it goes after Undo.
    func testMergeSwipeIsSentAfterTheUndoWindowWithoutAReview() throws {
        let app = try open(undo: 2)
        swipe(app, approve: true)
        XCTAssertTrue(app.staticTexts["Approved"].waitForExistence(timeout: 5))
        attach(app, "merge-undo-toast")
        XCTAssertFalse(app.buttons["Review"].exists)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 15))
        XCTAssertFalse(app.navigationBars["Queued decision"].exists, "No second confirmation sheet")
        XCTAssertFalse(app.buttons["Confirm owner decision"].exists)
        report(app, contains: "prepares=1 confirms=1")
        attach(app, "merge-sent")
        XCTAssertTrue(element(app, "Owner request apq_fixtureapproval").waitForNonExistence(timeout: 10),
                      "A sent card leaves the list: " + app.debugDescription)
        // Done shows its own short row, not the card that just left with its buttons.
        XCTAssertTrue(element(app, "Owner done apq_fixtureapproval").waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertFalse(app.buttons["Queue approval"].exists, "The only approvable card was sent")
    }
    func testCompletedApprovalOpensFullReadOnlyDetails() throws {
        let app = try open(undo: 1)
        swipe(app, approve: true)
        report(app, contains: "prepares=1 confirms=1")
        let done = app.buttons["Owner done apq_fixtureapproval"]
        scroll(app, to: done)
        done.tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Synthetic agent note. [Approve now](https://example.com) is plain text."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["demo/repo#12"].exists)
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", String(repeating: "c", count: 40))).firstMatch.exists)
        let status = element(app, "Owner detail Status")
        scroll(app, to: status)
        XCTAssertEqual(status.label, "Approved")
        let environment = element(app, "Owner detail Environment")
        scroll(app, to: environment)
        XCTAssertEqual(environment.label, "staging")
        XCTAssertTrue(element(app, "Owner detail Decided").exists)
        XCTAssertTrue(element(app, "Owner detail Requested").exists)
        XCTAssertTrue(element(app, "Owner detail Expiry").exists)
        attach(app, "completed-approval-details")
        XCTAssertFalse(app.buttons["Queue detail approve"].exists)
        XCTAssertFalse(app.buttons["Queue detail deny"].exists)
        app.buttons["Done"].tap()
        report(app, contains: "prepares=1 confirms=1")
        report(app, contains: "reads=3")
    }

    func testAnsweredQuestionOpensPromptAndAnswerWithoutAnswerControls() throws {
        let app = try openSwipes(undo: 1)
        swipe(app, approve: true, "huq_fixtureyesno")
        report(app, contains: "prepares=1 confirms=1")
        let done = app.buttons["Owner done huq_fixtureyesno"]
        scroll(app, to: done)
        done.tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts[Self.yesNo].waitForExistence(timeout: 10))
        let answer = element(app, "Owner detail Answer")
        scroll(app, to: answer)
        XCTAssertEqual(answer.label, "yes")
        XCTAssertEqual(element(app, "Owner detail Status").label, "Answered")
        XCTAssertFalse(app.buttons["Answer sheet yes"].exists)
        XCTAssertFalse(app.buttons["Answer sheet no"].exists)
        XCTAssertFalse(element(app, "Owner question answer").exists)
        attach(app, "completed-question-details")
        app.buttons["Done"].tap()
        report(app, contains: "prepares=1 confirms=1")
    }

    // Build 82: leaving the app inside the Undo window dropped the approval, and the card came back.
    func testLeavingTheAppRightAfterApprovingStillSendsIt() throws {
        let app = try open(undo: 60)
        swipe(app, approve: true)
        XCTAssertTrue(app.buttons["Undo"].waitForExistence(timeout: 10))
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for: .runningBackground, timeout: 10) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(element(app, "Inbox updated time").waitForExistence(timeout: 10))
        report(app, contains: "prepares=1 confirms=1")
        XCTAssertTrue(element(app, "Owner request apq_fixtureapproval").waitForNonExistence(timeout: 5))
        attach(app, "approved-then-left")
    }
    func testPeekShowsBothSidesWithoutDeciding() throws {
        // The peek is over before the app is idle, so photograph it from another thread.
        let taken = expectation(description: "peek")
        taken.expectedFulfillmentCount = 60
        DispatchQueue.global().async {
            for index in 0..<60 {
                let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
                shot.name = String(format: "peek-%02d", index)
                shot.lifetime = .keepAlways
                DispatchQueue.main.async { self.add(shot); taken.fulfill() }
                Thread.sleep(forTimeInterval: 0.15)
            }
        }
        let app = try openSwipes(peek: true)
        wait(for: [taken], timeout: 60)
        XCTAssertTrue(element(app, "Owner request huq_fixtureyesno").exists)
        report(app, contains: "prepares=0 confirms=0")
    }
    private func openWhy(_ app: XCUIApplication, _ id: String, from name: String = "planner") {
        let why = app.buttons["Owner request why " + id]
        scroll(app, to: why)
        why.tap()
        XCTAssertTrue(app.navigationBars["Why \(name) is asking"].waitForExistence(timeout: 5))
    }
    func testWhyShowsTheReasonAndRepliesWithoutDeciding() throws {
        let app = try openSwipes()
        openWhy(app, "apq_fixturererun")
        XCTAssertEqual(element(app, "Why reason").label, "One test timed out on the last run.")
        XCTAssertEqual(app.buttons["Why open session"].label, "Open session")
        XCTAssertEqual(element(app, "Why context").label, "Asked by planner in \"Release screenshots\".")
        XCTAssertFalse(app.buttons["Why send"].isEnabled)
        attach(app, "why-approval")
        element(app, "Why reply").tap()
        element(app, "Why reply").typeText("Which test?")
        app.buttons["Why send"].tap()
        XCTAssertTrue(element(app, "Why reply sent").waitForExistence(timeout: 5))
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
        XCTAssertTrue(element(app, "Why reply sent").isHittable)
        attach(app, "why-reply-sent")
        app.buttons["Done"].tap()
        report(app, contains: "prepares=0 confirms=0")
        report(app, contains: "replies=1 keys=1 to=planner text=About your request \"PR ops")
        XCTAssertTrue(element(app, "Owner request apq_fixturererun").exists)
    }
    func testWhyOpensTheSessionThatAsked() throws {
        let app = try openSwipes()
        openWhy(app, "huq_fixtureyesno")
        XCTAssertEqual(element(app, "Why reason").label, "No reason given")
        XCTAssertEqual(app.buttons["Why open session"].label, "Open session")
        attach(app, "why-question")
        app.buttons["Why open session"].tap()
        XCTAssertTrue(app.buttons["Back to Sessions"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.navigationBars["Why planner is asking"].exists)
    }
    func testTheNameOnACardOpensTheSessionThatAsked() throws {
        let app = try openSwipes()
        let name = app.buttons["Owner request session huq_fixtureyesno"]
        scroll(app, to: name)
        XCTAssertEqual(name.label, "planner. Open session")
        attach(app, "card-session-link")
        name.tap()
        XCTAssertTrue(app.buttons["Back to Sessions"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.navigationBars["Request details"].exists)
    }
    func testTheNameOnACardOpensTheAgentWhenNoSessionWasRecorded() throws {
        let app = try openSwipes()
        let name = app.buttons["Owner request session huq_fixturechoice"]
        scroll(app, to: name)
        XCTAssertEqual(name.label, "planner. Open planner's current session")
        name.tap()
        XCTAssertTrue(app.buttons["Back to Sessions"].waitForExistence(timeout: 10))
    }
    func testTheNameOnACardShowsDetailsWhenTheAgentCannotBeReached() throws {
        let app = try openSwipes()
        let name = element(app, "Owner request requester huq_fixtureunsure")
        scroll(app, to: name)
        XCTAssertFalse(app.buttons["Owner request session huq_fixtureunsure"].exists)
        name.tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
    }
    func testWhyKeepsAFailedReplyAndSendsTheSameMessageAgain() throws {
        let app = try open(["-RelayUITestOwnerSwipe", "-RelayUITestWhyReplyFails"], first: Self.yesNo)
        openWhy(app, "huq_fixtureyesno")
        element(app, "Why reply").tap()
        element(app, "Why reply").typeText("Which ones?")
        app.buttons["Why send"].tap()
        XCTAssertTrue(element(app, "Why reply failed").waitForExistence(timeout: 5))
        attach(app, "why-reply-failed")
        XCTAssertEqual(element(app, "Why reply").value as? String, "Which ones?")
        app.buttons["Why send"].tap()
        XCTAssertTrue(element(app, "Why reply sent").waitForExistence(timeout: 5))
        app.buttons["Done"].tap()
        report(app, contains: "replies=2 keys=1 to=planner")
    }
    func testWhyWorksWhenTheRequestNamesNoSession() throws {
        let app = try openSwipes()
        openWhy(app, "huq_fixturechoice")
        XCTAssertEqual(element(app, "Why reason").label, "No reason given")
        XCTAssertEqual(element(app, "Why context").label, "Asked by planner.")
        // The button must not claim that this is the session that asked.
        XCTAssertEqual(app.buttons["Why open session"].label, "Open planner's current session")
        XCTAssertTrue(element(app, "Why reply").exists)
        attach(app, "why-no-session-recorded")
        app.buttons["Why open session"].tap()
        XCTAssertTrue(app.buttons["Back to Sessions"].waitForExistence(timeout: 10))
    }
    func testDetailsShowWhy() throws {
        let app = try open(undo: 20)
        app.buttons["Owner request details apq_fixtureapproval"].tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        XCTAssertTrue(element(app, "Why reason").waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Why open session"].exists)
        attach(app, "why-in-details")
        app.buttons["Done"].tap()
        report(app, contains: "prepares=0 confirms=0")
    }
    func testWhySaysSoWhenTheAgentCannotBeReached() throws {
        let app = try openSwipes()
        openWhy(app, "huq_fixtureunsure", from: "archivist")
        XCTAssertTrue(element(app, "Why no session").exists)
        XCTAssertFalse(app.buttons["Why open session"].exists)
        XCTAssertFalse(element(app, "Why reply").exists)
    }
    /// Every decision goes out after its Undo window: nothing asks to confirm it again.
    private func sentWithoutReview(_ app: XCUIApplication) {
        XCTAssertTrue(app.buttons["Undo"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["Review"].exists)
        XCTAssertFalse(app.navigationBars["Queued decision"].exists)
    }
    func testRightSwipeApprovesAfterTheUndoWindowAndUndoTakesItBack() throws {
        let app = try open(undo: 15)
        attach(app, "pending-owner-inbox")
        swipe(app, approve: true)
        XCTAssertTrue(app.staticTexts["Approved"].waitForExistence(timeout: 10))
        sentWithoutReview(app)
        attach(app, "approval-undo-toast")
        // Undo discards the prepared card, without sending a decision.
        app.buttons["Undo"].tap()
        XCTAssertTrue(app.buttons["Undo"].waitForNonExistence(timeout: 10))
        report(app, contains: "confirms=0")
        XCTAssertTrue(app.navigationBars["Inbox"].exists, "Undo must keep the current destination while the shared Inbox updates")
        XCTAssertFalse(app.navigationBars["Request details"].exists, "A swipe must not also open the detail button beneath it")
        XCTAssertFalse(app.staticTexts["What should your agents do?"].exists)
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].waitForExistence(timeout: 5))
        // One tap on its button sends it once the window closes.
        app.buttons["Queue approval"].firstMatch.tap()
        sentWithoutReview(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 30))
        report(app, contains: "confirms=1")
        attach(app, "confirmed-approval")
    }
    func testLeftSwipeDeniesAfterTheUndoWindow() throws {
        let app = try open()
        swipe(app, approve: false)
        XCTAssertTrue(app.staticTexts["Denied"].waitForExistence(timeout: 10))
        sentWithoutReview(app)
        attach(app, "denial-undo-toast")
        XCTAssertTrue(app.staticTexts["Decision confirmed: denied."].waitForExistence(timeout: 15))
        report(app, contains: "confirms=1")
    }
    func testConflictRefetchesPendingRequestAndNeedsNewCard() throws {
        let app = try open(["-RelayUITestOwnerApprovalConflict"])
        app.buttons["Queue approval"].firstMatch.tap()
        sentWithoutReview(app)
        XCTAssertTrue(app.staticTexts["This card changed or expired. Refresh and review it again."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Merge · demo/repo#12"].exists)
        report(app, contains: "confirms=1")
        app.buttons["Queue approval"].firstMatch.tap()
        sentWithoutReview(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 10))
        report(app, contains: "prepares=2 confirms=2")
    }
    func testLostCommitResponseReadsStateAndNeverReposts() throws {
        let app = try open(["-RelayUITestOwnerApprovalResponseLost"])
        app.buttons["Queue approval"].firstMatch.tap()
        sentWithoutReview(app)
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
        // One tap on the card answers: no sheet in between.
        let choice = app.buttons["Owner card choice friday"]
        XCTAssertTrue(choice.waitForExistence(timeout: 10))
        if !choice.isHittable { app.swipeUp() }
        choice.tap()
        XCTAssertTrue(app.staticTexts["Answered"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Friday"].exists)
        XCTAssertTrue(app.staticTexts["Decision confirmed: answered."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }

    func testDetailReReadsConditionsAndApprovesAfterTheUndoWindow() throws {
        let app = try open()
        app.buttons["Owner request details apq_fixtureapproval"].tap()
        XCTAssertTrue(app.navigationBars["Request details"].waitForExistence(timeout: 10))
        let approve = app.buttons["Queue detail approve"]
        XCTAssertTrue(approve.waitForExistence(timeout: 10))
        if !approve.isHittable { app.swipeUp() }
        attach(app, "approval-detail")
        approve.tap()
        report(app, contains: "confirms=0")
        sentWithoutReview(app)
        XCTAssertTrue(app.staticTexts["Decision confirmed: approved."].waitForExistence(timeout: 10))
        report(app, contains: "confirms=1")
    }
    func testDetailDenialIsSentAfterTheUndoWindow() throws {
        let app = try open()
        app.buttons["Owner request details apq_fixtureapproval"].tap()
        let deny = app.buttons["Queue detail deny"]
        XCTAssertTrue(deny.waitForExistence(timeout: 10))
        if !deny.isHittable { app.swipeUp() }
        deny.tap()
        report(app, contains: "confirms=0")
        sentWithoutReview(app)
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
