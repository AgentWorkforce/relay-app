import XCTest

/// DM threads with persistent agents (relay #2463) against the offline
/// `-RelayUITestThreads` fixture: Skip and a layered lead, on iPhone and iPad.
final class DMThreadsUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func waitFor(_ format: String, _ element: XCUIElement, timeout: TimeInterval = 10) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: NSPredicate(format: format), object: element)
        return XCTWaiter.wait(for: [expectation], timeout: timeout) == .completed
    }

    private var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }

    private func launch(_ extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestThreads"] + extra
        app.launch()
        let menu = app.buttons["Toggle navigation menu"]
        if menu.waitForExistence(timeout: 10) {
            showAlphaChats(app)
        } else if app.buttons["Messages"].exists {
            app.buttons["Messages"].firstMatch.tap()
        }
        return app
    }

    private func showAlphaChats(_ app: XCUIApplication) {
        if app.buttons["Back to Sessions"].exists { app.buttons["Back to Sessions"].tap() }
        if !app.buttons["Orchestrator"].firstMatch.isHittable {
            app.buttons["Toggle navigation menu"].tap()
        }
    }

    private func openConversation(_ app: XCUIApplication, _ peer: String) {
        let recent = app.buttons["Alpha recent chat \(peer)"]
        if app.buttons["Toggle navigation menu"].exists || recent.exists {
            if !recent.isHittable { showAlphaChats(app) }
            XCTAssertTrue(recent.waitForExistence(timeout: 15), "No Alpha conversation with \(peer)")
            recent.tap()
        } else {
            let row = app.staticTexts[peer].firstMatch
            XCTAssertTrue(row.waitForExistence(timeout: 15), "No conversation with \(peer)")
            row.tap()
        }
    }

    private func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    private func text(_ app: XCUIApplication, containing value: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", value)).firstMatch
    }

    /// A message in the open DM's main list (not its header or the conversation list).
    private func mainList(_ app: XCUIApplication, containing value: String) -> XCUIElement {
        element(app, "Conversation thread").descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", value)).firstMatch
    }

    func testContextMenuOpensAnAgentDMThreadInAlphaSessionLog() {
        let app = launch()
        openConversation(app, "layered-lead")
        let root = mainList(app, containing: "Staging smoke run finished.")
        XCTAssertTrue(root.waitForExistence(timeout: 10))
        root.press(forDuration: 1.2)
        app.buttons["Reply in thread"].firstMatch.tap()
        XCTAssertTrue(element(app, "Thread view").waitForExistence(timeout: 10))
        XCTAssertTrue(element(app, "Thread reply field").exists)
        XCTAssertTrue(text(app, containing: "All 14 checks are green.").waitForExistence(timeout: 10))
        attach(app, "\(device)-alpha-session-log-context-menu")
    }

    func testSkipRootChipOpensTheThreadAndANestedReplyKeepsTheRoot() {
        let app = launch()
        openConversation(app, "skip")
        XCTAssertTrue(text(app, containing: "Nightly triage is done").waitForExistence(timeout: 10))
        XCTAssertTrue(text(app, containing: "Thanks, I will look after lunch.").exists)
        // Thread replies stay out of the main list.
        XCTAssertFalse(mainList(app, containing: "Which one is most urgent?").exists)
        XCTAssertFalse(mainList(app, containing: "The delivery fix").exists)
        let chip = element(app, "Thread chip")
        XCTAssertTrue(chip.waitForExistence(timeout: 10))
        XCTAssertTrue(chip.label.hasPrefix("2 replies"), "Got chip: \(chip.label)")
        attach(app, "\(device)-1-dm-list-chips")

        chip.tap()
        let thread = element(app, "Thread view")
        XCTAssertTrue(thread.waitForExistence(timeout: 10))
        XCTAssertTrue(text(app, containing: "Which one is most urgent?").waitForExistence(timeout: 10))
        XCTAssertTrue(text(app, containing: "The delivery fix").exists)
        XCTAssertTrue(text(app, containing: "Nightly triage is done").exists, "The thread shows its root")
        let replies = app.descendants(matching: .any).matching(identifier: "Thread reply")
        XCTAssertEqual(replies.count, 2)
        XCTAssertEqual(replies.element(boundBy: 0).label, "Which one is most urgent?", "Replies are oldest first")
        XCTAssertEqual(replies.element(boundBy: 1).label, "The delivery fix: it blocks the other two.")
        attach(app, "\(device)-2-thread-view")

        // Answer the second reply: a nested reply.
        let replyButtons = app.buttons.matching(identifier: "Reply to thread message")
        XCTAssertEqual(replyButtons.count, 2)
        replyButtons.element(boundBy: 1).tap()
        XCTAssertTrue(element(app, "Thread reply target").waitForExistence(timeout: 5))
        let field = element(app, "Thread reply field")
        field.tap()
        field.typeText("Ship the delivery fix first")
        app.buttons["Send thread reply"].tap()
        let posts = element(app, "ui-test-thread-posts")
        XCTAssertTrue(waitFor("label == 's_reply_2>s_root_1>s_reply_2'", posts), "Got posts: \(posts.label)")
        XCTAssertTrue(text(app, containing: "Ship the delivery fix first").waitForExistence(timeout: 10))
        XCTAssertTrue(XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: "count == 3"), object: replies)],
                                     timeout: 10) == .completed, "Got \(replies.count) replies")
        attach(app, "\(device)-3-thread-after-nested-reply")

        app.buttons["Close thread"].tap()
        XCTAssertTrue(waitFor("label BEGINSWITH '3 replies'", element(app, "Thread chip")), "The root summary counts the reply")
        XCTAssertFalse(mainList(app, containing: "Ship the delivery fix first").exists, "The reply stays out of the main list")
    }

    func testRealtimeReplyMarksTheLayeredLeadThreadUnreadUntilRead() {
        let app = launch(["-RelayUITestThreadRealtime"])
        openConversation(app, "layered-lead")
        XCTAssertTrue(text(app, containing: "Staging smoke run finished.").waitForExistence(timeout: 10))
        // The realtime reply may already have arrived on a slow launch; the
        // initial count is checked by testRealtimeReplyLandsInTheOpenThread.
        XCTAssertFalse(mainList(app, containing: "All 14 checks are green.").exists)

        // The agent's new nested reply arrives through the push handler.
        let unread = element(app, "Thread chip unread")
        XCTAssertTrue(unread.waitForExistence(timeout: 25), "The new reply marks the thread unread")
        XCTAssertTrue(unread.label.hasPrefix("2 replies"), "Got chip: \(unread.label)")
        XCTAssertFalse(mainList(app, containing: "Follow-up: the flaky check").exists, "It stays out of the main list")
        if app.buttons["Back to Sessions"].exists {
            showAlphaChats(app)
            let recent = app.buttons["Alpha recent chat layered-lead"]
            XCTAssertTrue(waitFor("value CONTAINS 'In thread: Follow-up'", recent),
                          "The Alpha recent-chat preview marks it as a thread reply")
            openConversation(app, "layered-lead")
        } else {
            XCTAssertTrue(text(app, containing: "In thread: Follow-up").exists, "The preview marks it as a thread reply")
        }
        attach(app, "\(device)-4-realtime-unread-chip")

        unread.tap()
        XCTAssertTrue(text(app, containing: "Follow-up: the flaky check").waitForExistence(timeout: 10))
        XCTAssertTrue(text(app, containing: "In reply to layered-lead").exists, "The nested reply shows its parent")
        app.buttons["Close thread"].tap()
        XCTAssertTrue(element(app, "Thread chip").waitForExistence(timeout: 10))
        XCTAssertFalse(unread.exists, "Reading the thread clears its unread state")
    }

    func testRealtimeReplyLandsInTheOpenThread() {
        let app = launch(["-RelayUITestThreadRealtimeInThread"])
        openConversation(app, "layered-lead")
        let chip = element(app, "Thread chip")
        XCTAssertTrue(chip.waitForExistence(timeout: 10), "No read chip")
        chip.tap()
        XCTAssertTrue(text(app, containing: "All 14 checks are green.").waitForExistence(timeout: 10), "Thread did not load")
        let count = element(app, "Thread reply count")
        XCTAssertTrue(waitFor("label == '1 reply'", count), "Count was \(count.label)")
        XCTAssertTrue(text(app, containing: "Follow-up: the flaky check").waitForExistence(timeout: 25),
                      "The realtime reply shows in the open thread")
        XCTAssertTrue(waitFor("label == '2 replies'", count), "Count was \(count.label)")
        attach(app, "\(device)-5-realtime-open-thread")
        app.buttons["Close thread"].tap()
        let read = element(app, "Thread chip")
        XCTAssertTrue(waitFor("label BEGINSWITH '2 replies'", read), "The root summary updated too")
        XCTAssertFalse(element(app, "Thread chip unread").exists, "Seen in the open thread: not unread")
    }
}
