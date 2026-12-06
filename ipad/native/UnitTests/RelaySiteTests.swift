import XCTest
@testable import AgentRelayiPad

final class RelaySiteTests: XCTestCase {
    func testProductionAndStagingOrigins() {
        XCTAssertEqual(RelaySite.production.cloudAPI, "https://agentrelay.com/cloud/api/v1")
        XCTAssertEqual(RelaySite.production.defaultRelaycast, "https://cast.agentrelay.com")
        XCTAssertEqual(RelaySite.staging.cloudAPI, "https://app.public-staging.agentrelay.com/cloud/api/v1")
        XCTAssertEqual(RelaySite.staging.defaultRelaycast, "https://cast.public-staging.agentrelay.com")
    }

    func testSignInLinkMustBelongToSelectedSite() {
        for site in [RelaySite.production, .staging] {
            XCTAssertTrue(site.acceptsSignIn(URL(string: site.origin + "/cloud/device?code=123")!))
            let other = site == .production ? RelaySite.staging : RelaySite.production
            XCTAssertFalse(site.acceptsSignIn(URL(string: other.origin + "/cloud/device")!))
            XCTAssertFalse(site.acceptsSignIn(URL(string: "https://" + site.siteHost + ".evil.example/cloud/device")!))
            XCTAssertFalse(site.acceptsSignIn(URL(string: "http://" + site.siteHost + "/cloud/device")!))
            XCTAssertFalse(site.acceptsSignIn(URL(string: "https://person@" + site.siteHost + "/cloud/device")!))
        }
    }

    func testBuildSelectsExpectedSiteAndIdentityContainer() {
        switch Bundle.main.bundleIdentifier {
        case "com.agentworkforce.relayipad.alpha": XCTAssertEqual(RelaySite.current, .staging)
        case "com.agentworkforce.relayipad": XCTAssertEqual(RelaySite.current, .production)
        default: XCTFail("Unexpected app identity")
        }
    }
}
