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
            "Hidden chats and Delete from Cloud",
            "Sessions on the relay",
        ])
        XCTAssertEqual(points[1].detail, "POLICY")
        XCTAssertTrue(points[2].detail.contains("tool calls and reasoning"))
        XCTAssertTrue(points[4].detail.contains("Unhide") && points[4].detail.contains("Delete from Cloud"))
        XCTAssertEqual(SharingDisclosureCopy.title, "Before you choose what to share")
    }

    func testSignInNamesTheSelectedPolicyItStartsWith() {
        XCTAssertEqual(
            SharingDisclosureCopy.signInPolicy,
            "Your upload policy is “Only sessions I choose”. Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        )
    }

    /// Settings names the policy in effect: the organization's when it sets
    /// one, else the person's choice.
    func testSettingsNamesTheEffectivePolicy() {
        XCTAssertEqual(
            GlobalSessionSharingSettings.disclosurePolicy(enforced: nil, chosen: .new, independent: true),
            "Your upload policy is “Automatically upload new sessions”. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        )
        XCTAssertEqual(
            GlobalSessionSharingSettings.disclosurePolicy(enforced: .selected, chosen: .all, independent: true),
            "Your upload policy is “Only sessions I choose”. Managed by your organization. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        )
        XCTAssertEqual(SharingDisclosureCopy.managed, OrganizationPolicy.managed)
    }

    func testOlderCoreKeepsTheCoupledUploadWarning() {
        XCTAssertEqual(GlobalSessionSharingSettings.disclosurePolicy(enforced: nil, chosen: .selected, independent: false),
                       "Your upload policy is “Only sessions I choose”. On this background service, connecting a session to Relay can also upload its history.")
    }

    func testSessionHintsDistinguishOlderMigratedAndIndependentCores() {
        let cases: [(Bool?, String)] = [
            (nil, SharingDisclosureCopy.sessionUploadLegacy),
            (true, SharingDisclosureCopy.sessionUploadFollowsPolicy),
            (false, SharingDisclosureCopy.sessionUploadIndependent),
        ]
        for (marker, uploadHelp) in cases {
            XCTAssertEqual(SharingDisclosureCopy.sessionUploadHelp(followsUploadPolicy: marker), uploadHelp)
            XCTAssertEqual(SharingDisclosureCopy.sessionRelayHelp(hasUploadHistory: true, followsUploadPolicy: marker),
                           marker == nil ? SharingDisclosureCopy.sessionRelayLegacy : SharingDisclosureCopy.sessionRelayIndependent)
            XCTAssertEqual(SharingDisclosureCopy.sessionRelayHelp(hasUploadHistory: false, followsUploadPolicy: marker),
                           SharingDisclosureCopy.sessionRelay)
        }
        XCTAssertTrue(SharingDisclosureCopy.sessionUploadFollowsPolicy.contains("connecting a session yourself doesn't upload it"))
        XCTAssertTrue(SharingDisclosureCopy.sessionUploadIndependent.contains("controlled separately"))
    }

    /// The disclosure's Unhide and Delete from Cloud are the actions it
    /// explains.
    func testUnhideAndDeleteNameTheSessionActions() throws {
        let sources = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/RelayDesktop")
        let sidebar = try String(contentsOf: sources.appendingPathComponent("LocalSessionSidebar.swift"), encoding: .utf8)
        XCTAssertTrue(sidebar.contains("\"Delete from Cloud\""))
        XCTAssertEqual(AgentChatsPanel.unhide, "Unhide")
        XCTAssertTrue(SharingDisclosureCopy.hideDeleteDetail.contains(AgentChatsPanel.unhide))
    }
}
