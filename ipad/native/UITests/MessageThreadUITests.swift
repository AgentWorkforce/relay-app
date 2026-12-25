import XCTest

final class MessageThreadUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func open(extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestMessageThreads"] + extra
        app.launch()
        if app.buttons["Toggle navigation menu"].waitForExistence(timeout: 15) {
            if !app.buttons["Sessions"].firstMatch.exists { app.buttons["Toggle navigation menu"].tap() }
            app.buttons["Sessions"].firstMatch.tap()
        } else if app.buttons["Messages"].waitForExistence(timeout: 15) {
            app.buttons["Messages"].firstMatch.tap()
        }
        let builder = app.staticTexts["builder"].firstMatch
        XCTAssertTrue(builder.waitForExistence(timeout: 15))
        builder.tap()
        let button = app.buttons["Open thread m_thread_root"]
        XCTAssertTrue(button.waitForExistence(timeout: 15))
        XCTAssertFalse(app.staticTexts["Existing thread reply"].exists, "replies belong under the parent")
        button.tap()
        XCTAssertTrue(app.otherElements["Thread message m_thread_reply"].waitForExistence(timeout: 15)
                      || app.staticTexts["Existing thread reply"].waitForExistence(timeout: 5))
        return app
    }

    func testOpenThreadRenderRepliesAndSend() {
        let app = open()
        let composer = app.textFields["Thread reply composer"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        composer.tap()
        composer.typeText("Thread answer")
        app.buttons["Send thread reply"].tap()
        XCTAssertTrue(app.staticTexts["Thread answer"].firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(app.staticTexts["2 replies"].firstMatch.waitForExistence(timeout: 15))
        let capture = XCTAttachment(screenshot: app.screenshot())
        capture.name = "thread-reply-sent"
        capture.lifetime = .keepAlways
        add(capture)
        app.buttons["Done"].tap()
        XCTAssertFalse(app.staticTexts["Thread answer"].exists)
        XCTAssertTrue(app.buttons["Open thread m_thread_root"].label.contains("2 replies"))
    }

    func testIncomingReplyUpdatesThreadAndParentWithoutFlattening() {
        let app = open(extra: ["-RelayUITestThreadLiveReply"])
        XCTAssertTrue(app.staticTexts["Live thread reply"].waitForExistence(timeout: 20))
        app.buttons["Done"].tap()
        XCTAssertFalse(app.staticTexts["Live thread reply"].exists)
        XCTAssertTrue(app.buttons["Open thread m_thread_root"].label.contains("2 replies"))
    }
}
