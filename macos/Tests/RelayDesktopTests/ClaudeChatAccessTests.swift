import XCTest
@testable import RelayDesktopCore

final class ClaudeChatAccessTests: XCTestCase {
    private func health(_ json: String) throws -> ClaudeCloudHealth {
        try JSONDecoder().decode(ClaudeCloudHealth.self, from: Data(json.utf8))
    }

    func testSignInAttentionOverridesAPreviousSuccessfulScan() throws {
        let previous = try health(#"{"state":"working","claude_code_sign_in":true}"#)
        let shown = ClaudeChatAccess.presentation(allowed: true, health: previous)
        XCTAssertEqual(shown.status, "Sign-in needed")
        XCTAssertEqual(shown.tone, .attention)
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: false, health: previous).tone, .neutral)
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: try health(#"{"state":"working"}"#)).tone, .working)
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: try health(#"{"state":"blocked"}"#)).tone, .attention)
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: nil).tone, .neutral)
    }

    func testFreshSetupShowsConsentBeforeSignInOrDiscovery() throws {
        let login = try health(#"{"state":"needs_attention","claude_code_sign_in":true}"#)
        let off = ClaudeChatAccess.presentation(allowed: false, health: login)
        XCTAssertEqual(off.status, "Chat access is off")
        XCTAssertFalse(off.offersSignIn)
        let allowed = ClaudeChatAccess.presentation(allowed: true, health: login)
        XCTAssertEqual(allowed.status, "Sign-in needed")
        XCTAssertTrue(allowed.offersSignIn)
    }

    func testHelperSetupDoesNotClaimDiscoveryOrAccessIsReady() throws {
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: nil).status, "Finding your chats")
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: try health(#"{"state":"blocked"}"#)).status, "Chat access needs attention")
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: try health(#"{"state":"working"}"#)).status, "Chat discovery is working")
        XCTAssertTrue(ClaudeChatAccess.discoveryDetail.contains("existing history-sharing choices"))
        XCTAssertTrue(ClaudeChatAccess.discoveryDetail.contains("Turn on Receive messages"))
    }

    func testAConsentedUnavailableSignInKeepsItsActionableReason() throws {
        let unavailable = try health(#"{"state":"needs_attention","reason":"Finish setup in Claude Desktop before signing in.","claude_code_sign_in":false}"#)
        XCTAssertEqual(ClaudeChatAccess.presentation(allowed: true, health: unavailable).detail, "Finish setup in Claude Desktop before signing in.")
        XCTAssertFalse(ClaudeChatAccess.presentation(allowed: false, health: unavailable).detail.contains("Finish setup"))
        let offered = try health(#"{"state":"blocked","reason":"Technical detail","claude_code_sign_in":true}"#)
        XCTAssertFalse(ClaudeChatAccess.presentation(allowed: true, health: offered).detail.contains("Technical detail"))
        let keychain = try health(#"{"state":"blocked","keychain_error_code":-25337,"reason":"Keychain access was denied. Turn Claude cloud sessions off and on again in Settings."}"#)
        let shown = ClaudeChatAccess.presentation(allowed: true, health: keychain).detail
        XCTAssertTrue(shown.contains("Keychain access was denied"))
        XCTAssertTrue(shown.contains("Check Claude access"))
        XCTAssertFalse(shown.contains("off and on"))
    }

    func testExplicitConsentChangesNoOtherSharingOrRelayChoice() throws {
        for allowed in [false, true] {
            let bytes = try JSONEncoder().encode(ClaudeChatAccess.change(allowed: allowed))
            let object = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Bool])
            XCTAssertEqual(object, ["claude_cloud_sessions": allowed])
        }
    }
}
