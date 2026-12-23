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
}
