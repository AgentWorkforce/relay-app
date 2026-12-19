import XCTest

/// Tapping a DM notification, against the offline `-RelayUITestThreads`
/// fixture: a thread reply push (with `thread_id`) opens its thread over the
/// DM; the same push without `thread_id` opens only the DM.
final class DMThreadsPushUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private var device: String { UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone" }

    private func attach(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func launch(_ extra: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestThreads"] + extra
        app.launch()
        return app
    }

    private func element(_ app: XCUIApplication, _ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    private func text(_ app: XCUIApplication, containing value: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", value)).firstMatch
    }

    private func waitFor(_ format: String, _ element: Any, timeout: TimeInterval = 10) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: NSPredicate(format: format), object: element)
        return XCTWaiter.wait(for: [expectation], timeout: timeout) == .completed
    }

    func testAThreadReplyNotificationOpensTheThread() {
        let app = launch(["-RelayUITestThreadPushTap", "-RelayUITestThreadReadCursor"])
        let thread = element(app, "Thread view")
        XCTAssertTrue(thread.waitForExistence(timeout: 20), "The thread opens from the notification")
        let root = element(app, "Thread root")
        XCTAssertTrue(waitFor("label CONTAINS 'Staging smoke run finished.'", root), "Got root: \(root.label)")
        let replies = app.descendants(matching: .any).matching(identifier: "Thread reply")
        XCTAssertTrue(waitFor("count == 1", replies))
        XCTAssertEqual(replies.element(boundBy: 0).label, "All 14 checks are green.")
        XCTAssertTrue(element(app, "Thread reply field").exists, "The composer is ready")
        // The fixture server shows its read cursor: the thread is marked read through the loaded reply.
        let probe = element(app, "ui-test-thread-posts")
        XCTAssertTrue(waitFor("label CONTAINS 'read>l_root_1>l_reply_1'", probe), "Got posts: \(probe.label)")
        attach(app, "\(device)-push-opens-thread")

        // Closing the thread leaves its DM open underneath.
        app.buttons["Close thread"].firstMatch.tap()
        XCTAssertTrue(waitFor("exists == false", thread))
        XCTAssertTrue(element(app, "Conversation thread").descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "Great, thank you.")).firstMatch.waitForExistence(timeout: 10))
        attach(app, "\(device)-push-thread-closed-dm")
    }

    func testColdLaunchThreadTapOpensAfterTheRosterLoads() {
        let app = launch(["-RelayUITestColdThreadPushTap", "-RelayUITestThreadReadCursor"])
        XCTAssertTrue(element(app, "Thread view").waitForExistence(timeout: 20))
        XCTAssertTrue(waitFor("label CONTAINS 'Staging smoke run finished.'", element(app, "Thread root")))
        XCTAssertTrue(waitFor("label CONTAINS 'read>l_root_1>l_reply_1'", element(app, "ui-test-thread-posts")))
        attach(app, "\(device)-cold-launch-thread-tap")
    }

    func testANotificationWithoutAThreadOpensTheDM() {
        let app = launch(["-RelayUITestDMPushTap"])
        let dm = element(app, "Conversation thread").descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@", "Great, thank you.")).firstMatch
        XCTAssertTrue(dm.waitForExistence(timeout: 20), "The DM opens from the notification")
        XCTAssertTrue(text(app, containing: "Staging smoke run finished.").exists)
        // Give a thread every chance to appear: none does.
        XCTAssertFalse(element(app, "Thread view").waitForExistence(timeout: 4))
        attach(app, "\(device)-push-opens-dm")
    }
}
