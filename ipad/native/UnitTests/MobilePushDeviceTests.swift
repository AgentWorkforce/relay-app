import XCTest
@testable import AgentRelayiPad

final class MobilePushDeviceTests: XCTestCase {
    private func check(_ registering: Bool, environment: String) throws {
        let token = String(repeating: "a", count: 64)
        let request = MobilePushDeviceRequest(token: token, environment: environment, registering: registering,
                                              topic: "com.agentworkforce.relayipad.alpha")
        let wire = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONSerialization.data(withJSONObject: request.body)) as? [String: String])
        XCTAssertEqual(request.method, registering ? "PUT" : "DELETE")
        XCTAssertEqual(wire, ["device_token": token, "environment": environment,
                              "apns_topic": "com.agentworkforce.relayipad.alpha"])
    }
    func testAlphaRegisterIncludesTopicAndEnvironment() throws {
        try check(true, environment: "sandbox")
        try check(true, environment: "production")
    }
    func testAlphaDeleteIncludesSameTopicAndEnvironment() throws {
        try check(false, environment: "sandbox")
        try check(false, environment: "production")
    }
    func testPushTopicUsesActualBuildIdentity() {
        let request = MobilePushDeviceRequest(token: "fixture", environment: "production", registering: true)
        XCTAssertEqual(request.body["apns_topic"] as? String, Bundle.main.bundleIdentifier)
        #if RELAY_STAGING
        XCTAssertEqual(request.body["apns_topic"] as? String, "com.agentworkforce.relayipad.alpha")
        #endif
    }
}
