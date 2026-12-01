import XCTest
@testable import RelayDesktopCore

final class AntigravityMessagesTests: XCTestCase {
    func testCopyNamesTheExplicitReversibleConnection() {
        XCTAssertEqual(AntigravityMessages.title, "Antigravity incoming messages")
        XCTAssertEqual(AntigravityMessages.connectAction, "Connect")
        XCTAssertEqual(AntigravityMessages.disconnectAction, "Disconnect")
        XCTAssertTrue(AntigravityMessages.disconnectedDetail.contains("~/.gemini/config/hooks.json"))
        XCTAssertTrue(AntigravityMessages.connectedDetail.contains("removes only Agent Relay's managed hooks"))
    }

    func testRowAppearsOnlyWhenTheCoreOffersTheMacOSSetting() {
        XCTAssertFalse(AntigravityMessages.shows(setting: nil))
        XCTAssertTrue(AntigravityMessages.shows(setting: false))
        XCTAssertTrue(AntigravityMessages.shows(setting: true))
    }
}
