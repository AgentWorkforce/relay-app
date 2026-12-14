import XCTest
@testable import AgentRelayiPad

final class CloudDeviceGrantTests: XCTestCase {
    func testProgressStatesKeepPolling() {
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "authorization_pending", status: 400), .keepPolling)
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "slow_down", status: 400), .slowDown)
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "Too many token requests", status: 429), .keepPolling)
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "Unable to complete device authorization", status: 503), .keepPolling)
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "Agent Relay returned HTTP 502", status: 502), .keepPolling)
    }

    func testDeadDeviceCodesStartOverWithReadableMessage() {
        for code in ["invalid_grant", "expired_token", "access_denied"] {
            guard case .startOver(let message) = CloudDeviceGrantPoll.classify(message: code, status: 400) else {
                return XCTFail("\(code) should start sign-in over")
            }
            XCTAssertFalse(message.contains("_"), "\(code) should not show the raw OAuth code")
        }
    }

    func testOtherErrorsFail() {
        XCTAssertEqual(CloudDeviceGrantPoll.classify(message: "invalid_request", status: 400), .fail)
    }
    func testNativeStartAndExchangeMatchRFC7636Fixture() throws {
        let proof = CloudNativeDeviceGrant(verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")
        XCTAssertEqual(proof.startBody["client_kind"] as? String, "ios_native")
        XCTAssertEqual(proof.startBody["code_challenge_method"] as? String, "S256")
        XCTAssertEqual(proof.startBody["code_challenge"] as? String, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        XCTAssertNil(proof.startBody["code_verifier"])
        let body = proof.tokenBody(deviceCode: "fixture-device-code")
        XCTAssertEqual(body["device_code"] as? String, "fixture-device-code")
        XCTAssertEqual(body["code_verifier"] as? String, proof.verifier)
        XCTAssertEqual(body["grant_type"] as? String, "urn:ietf:params:oauth:grant-type:device_code")
    }
    func testNativeProofHasFreshUnreservedEntropy() throws {
        let first = try CloudNativeDeviceGrant.create()
        let second = try CloudNativeDeviceGrant.create()
        XCTAssertNotEqual(first.verifier, second.verifier)
        XCTAssertNotNil(first.verifier.range(of: "^[A-Za-z0-9_-]{43}$", options: .regularExpression))
        XCTAssertEqual((first.startBody["code_challenge"] as? String)?.count, 43)
    }
    func testNativeWorkspaceComesFromRedeemedGrantNotWhoami() throws {
        let id = "C6F63F49-89FA-4364-8345-5ABB6811F006"
        let tokens: [String: Any] = ["client_kind": "ios_native", "workspace_id": id,
                                   "currentWorkspace": ["id": "00000000-0000-4000-8000-000000000001"]]
        XCTAssertEqual(try CloudNativeDeviceGrant.workspace(from: tokens), id.lowercased())
        XCTAssertThrowsError(try CloudNativeDeviceGrant.workspace(from: ["workspace_id": id]))
        XCTAssertThrowsError(try CloudNativeDeviceGrant.workspace(from: ["client_kind": "ios_native", "workspace_id": "invalid"]))
        XCTAssertThrowsError(try CloudNativeDeviceGrant.workspace(from: ["client_kind": "cli", "workspace_id": id]))
    }

    func testLegacyStagingMessagingDoesNotClaimNativeWorkspace() throws {
        let generic: [String: Any] = ["access_token": "fixture-access", "workspace_id": "00000000-0000-4000-8000-000000000001"]
        XCTAssertNil(try CloudNativeDeviceGrant.messagingWorkspace(from: generic, allowLegacy: true))
        XCTAssertThrowsError(try CloudNativeDeviceGrant.messagingWorkspace(from: generic, allowLegacy: false))
        for malformed: [String: Any] in [
            ["client_kind": "ios_native"],
            ["client_kind": "ios_native", "workspace_id": "invalid"],
            ["client_kind": "desktop"],
            ["client_kind": NSNull()]
        ] {
            XCTAssertThrowsError(try CloudNativeDeviceGrant.messagingWorkspace(from: malformed, allowLegacy: true))
        }
    }

}
