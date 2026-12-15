import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// The sidebar header and Needs your input name the site the account is on,
/// word for word as on Linux and Windows (`gtk/src/models/site.rs`).
@MainActor
final class SiteBadgeTests: XCTestCase {
    func testProductionIsNamedProduction() {
        XCTAssertEqual(SiteBadge(siteURL: "https://agentrelay.com"), .production)
        XCTAssertEqual(SiteBadge(siteURL: "https://agentrelay.com/"), .production)
        XCTAssertEqual(SiteBadge(siteURL: " https://AgentRelay.com \n"), .production)
        XCTAssertEqual(SiteBadge(siteURL: "https://app.agentrelay.com"), .production)
        XCTAssertEqual(SiteBadge(siteURL: "https://api.agentrelay.com:443"), .production)
        XCTAssertEqual(SiteBadge(siteURL: AppInfo.productionSiteURL), .production)
        XCTAssertEqual(SiteBadge.production.label, "Production")
        XCTAssertTrue(SiteBadge.production.isProduction)
    }

    func testThePublicStagingSiteIsNamedStaging() {
        XCTAssertEqual(SiteBadge(siteURL: "https://app.public-staging.agentrelay.com"), .staging)
        XCTAssertEqual(SiteBadge(siteURL: "https://api.public-staging.agentrelay.com/"), .staging)
        XCTAssertEqual(SiteBadge.staging.label, "Staging")
        XCTAssertFalse(SiteBadge.staging.isProduction)
    }

    func testAnyOtherSiteIsACustomHostByItsHostAlone() {
        XCTAssertEqual(SiteBadge(siteURL: "http://localhost:3100"), .custom(host: "localhost:3100"))
        XCTAssertEqual(SiteBadge(siteURL: "https://relay.example.com/path?q=1"), .custom(host: "relay.example.com"))
        XCTAssertEqual(SiteBadge(siteURL: "https://relay.example.com").label, "Custom host (relay.example.com)")
        // Production's host on another scheme or port is not production.
        XCTAssertEqual(SiteBadge(siteURL: "http://agentrelay.com"), .custom(host: "agentrelay.com"))
        XCTAssertEqual(SiteBadge(siteURL: "https://agentrelay.com:8443"), .custom(host: "agentrelay.com:8443"))
        // A lookalike is not production.
        XCTAssertEqual(SiteBadge(siteURL: "https://agentrelay.com.evil.example"), .custom(host: "agentrelay.com.evil.example"))
        // User info, path and query are never shown.
        let badge = SiteBadge(siteURL: "https://user:secret@relay.example.com/x?token=abc")
        XCTAssertEqual(badge.label, "Custom host (relay.example.com)")
        // A long host is cut short; no URL at all names no host.
        let long = String(repeating: "a", count: 80) + ".example"
        XCTAssertEqual(SiteBadge(siteURL: "https://\(long)").label, "Custom host (\(String(repeating: "a", count: 64))…)")
        XCTAssertEqual(SiteBadge(siteURL: "not a url").label, "Custom host")
        XCTAssertEqual(SiteBadge(siteURL: nil).label, "Custom host")
        XCTAssertEqual(SiteBadge(siteURL: "").label, "Custom host")
    }

    func testNeedsYourInputSaysWhichSiteAndWorkspaceItShowsWhenEmpty() {
        XCTAssertEqual(SiteBadge.heading(site: .production, workspace: "Acme"), "Production · Acme")
        XCTAssertEqual(SiteBadge.ownerInboxEmptyHint(site: .production, workspace: "Acme"),
                       "Showing Production · Acme. Items filed on another environment won't appear here.")
        XCTAssertEqual(SiteBadge.ownerInboxEmptyHint(site: .staging, workspace: "Acme"),
                       "Showing Staging · Acme. Items filed on another environment won't appear here.")
        XCTAssertEqual(SiteBadge.ownerInboxEmptyHint(site: .custom(host: "localhost:3100"), workspace: "Workspace"),
                       "Showing Custom host (localhost:3100) · Workspace. Items filed on another environment won't appear here.")
    }
}
