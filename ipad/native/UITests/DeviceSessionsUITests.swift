import XCTest

/// Synthetic session metadata. Never lists or revokes a real account session.
final class DeviceSessionsUITests: XCTestCase {
    func testSettingsListsCurrentDeviceAndRevokesAnotherSession() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-RelayUITestConversations", "-RelayUITestReset", "-RelayUITestDeviceSessions"]
        app.launch()
        let menu = app.buttons["Toggle navigation menu"]
        XCTAssertTrue(menu.waitForExistence(timeout: 10))
        menu.tap()
        app.buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Devices"].waitForExistence(timeout: 10))
        app.buttons["Devices"].tap()
        XCTAssertTrue(app.navigationBars["Devices"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Synthetic iPhone"].exists)
        XCTAssertTrue(app.staticTexts["This device"].exists)
        XCTAssertTrue(app.staticTexts["Synthetic iPad"].exists)
        app.buttons["Revoke session"].tap()
        let confirm = try XCTUnwrap(app.buttons.matching(identifier: "Revoke session").allElementsBoundByIndex.last)
        confirm.tap()
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: app.staticTexts["Synthetic iPad"])
        XCTAssertEqual(XCTWaiter.wait(for: [gone], timeout: 5), .completed)
        XCTAssertTrue(app.staticTexts["Synthetic iPhone"].exists)
    }
}
