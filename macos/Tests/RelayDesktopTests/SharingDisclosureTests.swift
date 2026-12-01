@testable import RelayDesktop
@testable import RelayDesktopCore
import XCTest

final class SharingDisclosureTests: XCTestCase {
    func testEveryPointIsCoveredInOrder() {
        let points = SharingDisclosureCopy.points(policy: "POLICY")
        XCTAssertEqual(points.map(\.title), [
            "Interactive CLI sessions",
            "Your upload policy",
            "Antigravity",
            "Your choices are kept",
            "Hide session or Delete from Cloud",
        ])
        XCTAssertEqual(points[1].detail, "POLICY")
        XCTAssertTrue(points[2].detail.contains("tool calls and reasoning"))
        XCTAssertTrue(points[4].detail.contains("Hide session") && points[4].detail.contains("Delete from Cloud"))
        XCTAssertEqual(SharingDisclosureCopy.title, "Before you choose what to share")
    }

    func testSignInNamesTheSelectedPolicyItStartsWith() {
        XCTAssertEqual(
            SharingDisclosureCopy.signInPolicy,
            "Your upload policy is “Only sessions I choose”. Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another. Sessions you put on the relay are always shared."
        )
    }

    /// Settings names the policy in effect: the organization's when it sets
    /// one, else the person's choice.
    func testSettingsNamesTheEffectivePolicy() {
        XCTAssertEqual(
            GlobalSessionSharingSettings.disclosurePolicy(enforced: nil, chosen: .new),
            "Your upload policy is “Automatically upload new sessions”. Sessions you put on the relay are always shared."
        )
        XCTAssertEqual(
            GlobalSessionSharingSettings.disclosurePolicy(enforced: .selected, chosen: .all),
            "Your upload policy is “Only sessions I choose”. Managed by your organization. Sessions you put on the relay are always shared."
        )
        XCTAssertEqual(SharingDisclosureCopy.managed, OrganizationPolicy.managed)
    }

    /// The disclosure's Hide and Delete names are the menu items it explains.
    func testHideAndDeleteNameTheSessionActions() throws {
        let sessions = try String(contentsOf: URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/RelayDesktop/LocalSessionsView.swift"), encoding: .utf8)
        XCTAssertTrue(sessions.contains("\"Hide session\""))
        XCTAssertTrue(sessions.contains("\"Delete from Cloud\""))
    }
}
