import XCTest
@testable import AgentRelayiPad

final class RelaySiteTests: XCTestCase {
    func testProductionAndStagingOrigins() {
        XCTAssertEqual(RelaySite.production.cloudAPI, "https://agentrelay.com/cloud/api/v1")
        XCTAssertEqual(RelaySite.production.legacyRelaycastFallback, "https://cast.agentrelay.com")
        XCTAssertEqual(RelaySite.staging.cloudAPI, "https://api.public-staging.agentrelay.com/cloud/api/v1")
        XCTAssertNil(RelaySite.staging.legacyRelaycastFallback)
        XCTAssertEqual(RelaySite.staging.origin, "https://app.public-staging.agentrelay.com")
        XCTAssertFalse(RelaySite.staging.acceptsSignIn(URL(string: RelaySite.staging.apiOrigin + "/cloud/device")!))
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
        let displayName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String
        switch Bundle.main.bundleIdentifier {
        case "com.agentworkforce.relayipad.alpha":
            XCTAssertEqual(RelaySite.current, .staging)
            XCTAssertEqual(displayName, "Agent Relay Alpha")
        case "com.agentworkforce.relayipad":
            XCTAssertEqual(RelaySite.current, .production)
            XCTAssertEqual(displayName, "Agent Relay")
        default: XCTFail("Unexpected app identity")
        }
    }
    func testControlVerificationEntryPointOnConfiguredAPIOrigin() {
        let path = "/cloud/api/v1/auth/device/approve?user_code=BCDF-GHJK"
        XCTAssertTrue(RelaySite.staging.acceptsSignIn(URL(string: RelaySite.staging.apiOrigin + path)!))
        XCTAssertTrue(RelaySite.staging.acceptsSignIn(URL(string: RelaySite.staging.apiOrigin + path + "&client_kind=ios_native")!))
    }

    func testAPIOriginAllowanceIsLimitedToDeviceConsent() {
        let api = RelaySite.staging.apiOrigin
        for link in [
            api + "/cloud/device?user_code=BCDF-GHJK",
            api + "/cloud/api/v1/auth/device/token?user_code=BCDF-GHJK",
            api + "/cloud/api/v1/auth/device/approve",
            api + "/cloud/api/v1/auth/device/approve?user_code=",
            api + "/cloud/api/v1/auth/device/approve?user_code=A&user_code=B",
            api + "/cloud/api/v1/auth/device/approve?user_code=A&next=https://example.test",
            api + "/cloud/api/v1/auth/device/approve?user_code=A&client_kind=desktop",
            api + "/cloud/api/v1/auth/device/approve?user_code=A#other",
            "http://api.public-staging.agentrelay.com/cloud/api/v1/auth/device/approve?user_code=A",
            "https://person@api.public-staging.agentrelay.com/cloud/api/v1/auth/device/approve?user_code=A",
            "https://api.public-staging.agentrelay.com:444/cloud/api/v1/auth/device/approve?user_code=A",
            "https://api.public-staging.agentrelay.com.evil.test/cloud/api/v1/auth/device/approve?user_code=A",
            RelaySite.production.origin + "/cloud/api/v1/auth/device/approve?user_code=A"
        ] {
            XCTAssertFalse(RelaySite.staging.acceptsSignIn(URL(string: link)!), link)
        }
    }

}
