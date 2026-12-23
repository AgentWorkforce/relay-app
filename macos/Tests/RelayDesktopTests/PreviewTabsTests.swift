import XCTest
@testable import RelayDesktopCore

final class PreviewTabsTests: XCTestCase {
    func testStableReleasesHideTheChatAndAgentsTabs() {
        XCTAssertFalse(PreviewTabs.shown(version: "2026.12.21"))
        XCTAssertFalse(PreviewTabs.shown(version: " 2026.12.21\n"))
        XCTAssertFalse(PreviewTabs.shown(version: "2026.12.21+686"))
    }

    func testBetaAndAlphaBuildsShowThem() {
        XCTAssertTrue(PreviewTabs.shown(version: "2026.12.2-beta.14"))
        XCTAssertTrue(PreviewTabs.shown(version: "2026.12.21-beta.1+686"))
    }

    func testDevelopmentBuildsShowThem() {
        XCTAssertTrue(PreviewTabs.shown(version: "0.0.0"))
        XCTAssertTrue(PreviewTabs.shown(version: "development build"))
        XCTAssertTrue(PreviewTabs.shown(version: ""))
        XCTAssertTrue(PreviewTabs.shown(version: "2026.12"))
        XCTAssertTrue(PreviewTabs.shown(version: "2026.12.x"))
    }
}
