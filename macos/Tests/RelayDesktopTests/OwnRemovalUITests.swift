@testable import RelayDesktop
@testable import RelayDesktopCore
import XCTest

final class OwnRemovalUITests: XCTestCase {
    func testWorkspaceCapabilityIsHiddenUnlessExplicitlyTrue() throws {
        let decoder = JSONDecoder()
        for json in ["{}", "{\"own_upload_removal\":null}", "{\"own_upload_removal\":false}", "{\"future_capability\":true}"] {
            let capability = try decoder.decode(WorkspaceCapabilities.self, from: Data(json.utf8))
            XCTAssertFalse(OwnRemovalVisibility.canShow(capability))
        }
        XCTAssertFalse(OwnRemovalVisibility.canShow(nil))
        let enabled = try decoder.decode(WorkspaceCapabilities.self, from: Data("{\"own_upload_removal\":true}".utf8))
        XCTAssertTrue(OwnRemovalVisibility.canShow(enabled))
        let unknown = try? decoder.decode(WorkspaceCapabilities.self, from: Data("{\"own_upload_removal\":\"future\"}".utf8))
        XCTAssertFalse(OwnRemovalVisibility.canShow(unknown))
    }

    func testOwnRemovalLeavesDeleteFromCloudAsSeparateAction() throws {
        let source = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/RelayDesktop/LocalSessionSidebar.swift")
        let sidebar = try String(contentsOf: source, encoding: .utf8)
        XCTAssertTrue(sidebar.contains("Button(\"Delete from Cloud\", role: .destructive)"))
        XCTAssertTrue(sidebar.contains("Button(\"Remove my uploaded Cloud copy\", role: .destructive)"))
        XCTAssertTrue(sidebar.contains("if model.ownRemovalCapability"))
    }
}
