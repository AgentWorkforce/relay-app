import XCTest

/// The Messages list puts unread conversations first, each group in the
/// server's most-recent-first order, and reorders when one is read. The
/// order and the unread markers are read from the accessibility tree and
/// written into every failure message and a text attachment, so a failure
/// explains itself without the Console. Fixture data only.
final class MessagesUnreadFirstUITests: XCTestCase {
    /// The rows' accessibility names: the reviewer and sam-lee are read,
    /// builder and tester unread.
    private let names = ["builder": "builder", "tester": "tester", "reviewer": "reviewer", "sam-lee": "Sam Lee"]

    override func setUp() {
        continueAfterFailure = false
    }

    private func row(_ app: XCUIApplication, _ key: String) -> XCUIElement {
        let name = names[key]!
        return app.buttons.matching(NSPredicate(format: "label == %@ OR label BEGINSWITH %@", name, name + ", ")).firstMatch
    }

    /// The rows on screen, top to bottom, each with "(unread)" when its
    /// label carries the unread marker.
    private func observedOrder(_ app: XCUIApplication) -> [String] {
        names.keys.compactMap { key -> (String, CGFloat)? in
            let element = row(app, key)
            guard element.exists else { return nil }
            let unread = element.label.contains("Unread messages")
            return (key + (unread ? " (unread)" : ""), element.frame.minY)
        }
        .sorted { $0.1 < $1.1 }
        .map(\.0)
    }

    private func waitForOrder(_ app: XCUIApplication, _ expected: [String], timeout: TimeInterval = 15) -> Bool {
        let predicate = NSPredicate { _, _ in self.observedOrder(app) == expected }
        let expectation = XCTNSPredicateExpectation(predicate: predicate, object: nil)
        return XCTWaiter.wait(for: [expectation], timeout: timeout) == .completed
    }

    private func attachScreenshot(_ app: XCUIApplication, _ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func attachOrder(_ order: [String], _ name: String) {
        let attachment = XCTAttachment(string: order.joined(separator: "\n"))
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    func testUnreadConversationsComeFirstAndMoveBackWhenRead() {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestUnreadOrder"]
        app.launch()
        if app.buttons["Messages"].waitForExistence(timeout: 15) { app.buttons["Messages"].firstMatch.tap() }
        XCTAssertTrue(row(app, "sam-lee").waitForExistence(timeout: 15), "Rows: \(observedOrder(app))")

        // Newest first on the server: reviewer, builder, sam-lee, tester.
        // Unread first, each group newest first.
        let initial = ["builder (unread)", "tester (unread)", "reviewer", "sam-lee"]
        let arrived = waitForOrder(app, initial)
        let before = observedOrder(app)
        attachOrder(before, "1-order-unread-first")
        attachScreenshot(app, "1-unread-builder-tester-above-read-reviewer-sam-lee")
        XCTAssertTrue(arrived, "Expected \(initial), observed \(before)")
        let builder = row(app, "builder"), tester = row(app, "tester")
        let reviewer = row(app, "reviewer"), sam = row(app, "sam-lee")
        XCTAssertLessThan(builder.frame.minY, tester.frame.minY, "Observed \(before)")
        XCTAssertLessThan(tester.frame.minY, reviewer.frame.minY, "Observed \(before)")
        XCTAssertLessThan(reviewer.frame.minY, sam.frame.minY, "Observed \(before)")

        // Opening builder marks it read.
        builder.tap()
        let posts = app.descendants(matching: .any)["ui-test-read-posts"].firstMatch
        XCTAssertTrue(posts.waitForExistence(timeout: 10))
        let posted = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == 'm_builder_1'"), object: posts)
        XCTAssertEqual(XCTWaiter.wait(for: [posted], timeout: 10), .completed, "Read posts: \(posts.label)")

        // Back on the list (a phone), or still open beside it (an iPad).
        if app.frame.width < 700 {
            app.navigationBars.buttons.element(boundBy: 0).tap()
            XCTAssertTrue(row(app, "sam-lee").waitForExistence(timeout: 10), "Rows: \(observedOrder(app))")
        }

        // Without a refresh, builder is back at its recency place among the read ones.
        let afterRead = ["tester (unread)", "reviewer", "builder", "sam-lee"]
        let moved = waitForOrder(app, afterRead)
        let after = observedOrder(app)
        attachOrder(after, "2-order-after-reading-builder")
        attachScreenshot(app, "2-after-reading-builder-tester-unread-then-reviewer-builder-sam-lee")
        XCTAssertTrue(moved, "Expected \(afterRead), observed \(after)")
        XCTAssertLessThan(tester.frame.minY, reviewer.frame.minY, "Observed \(after)")
        XCTAssertLessThan(reviewer.frame.minY, builder.frame.minY, "Observed \(after)")
        XCTAssertLessThan(builder.frame.minY, sam.frame.minY, "Observed \(after)")
    }
}
