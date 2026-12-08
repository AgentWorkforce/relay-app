import XCTest
@testable import RelayDesktopCore

/// Every case in `shared/beta-features/cases.json`, which
/// `gtk/src/beta_features.rs` checks too: beta and development builds show
/// beta features, stable builds never do.
final class BetaFeaturesTests: XCTestCase {
    func testBetaAndDevelopmentBuildsShowBetaFeaturesAndStableBuildsNeverDo() throws {
        struct Case: Decodable { let version: String; let beta: Bool }
        struct Cases: Decodable { let cases: [Case] }
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("shared/beta-features/cases.json")
        let cases = try JSONDecoder().decode(Cases.self, from: Data(contentsOf: file)).cases
        XCTAssertGreaterThan(cases.count, 10)
        for test in cases {
            XCTAssertEqual(BetaFeatures.isBeta(version: test.version), test.beta, test.version.debugDescription)
        }
    }

    /// A stable build gets v2026.12.4's Home: Skip summarizes the page,
    /// with no call button and no Your work. `MainWindowView` and `HomePage`
    /// read this value, so swapping or inverting a decision fails here.
    func testAStableBuildsHomeSummarizesThePageWithNoCallButtonOrYourWork() {
        for version in ["2026.12.5", "2026.11.28", ""] {
            let home = BetaFeatures.home(version: version)
            XCTAssertEqual(home.conversation, .pageSummary, version.debugDescription)
            XCTAssertTrue(home.summarizesPages, version.debugDescription)
            XCTAssertFalse(home.showsCallButton, version.debugDescription)
            XCTAssertFalse(home.showsYourWork, version.debugDescription)
        }
    }

    /// A beta or development build's Home is the person's direct messages
    /// with Skip, with the call button and Your work, and summarizes nothing
    /// on its own.
    func testABetaBuildsHomeIsTheSkipDMWithTheCallButtonAndYourWork() {
        for version in ["2026.12.6-beta.1", "2026.12.5-dev+504b508b", "0.0.0"] {
            let home = BetaFeatures.home(version: version)
            XCTAssertEqual(home.conversation, .skipDirectMessages, version.debugDescription)
            XCTAssertFalse(home.summarizesPages, version.debugDescription)
            XCTAssertTrue(home.showsCallButton, version.debugDescription)
            XCTAssertTrue(home.showsYourWork, version.debugDescription)
        }
    }
}
