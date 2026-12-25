#if DEBUG
import Foundation

/// An offline expanded native grant, driving the actual sign-in/bootstrap path.
/// In-memory credentials keep the fixture separate from the app's Keychain.
enum NativeFullSessionFixture {
    static var enabled: Bool {
        RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestNativeFullSession")
    }
    static let workspace = "00000000-0000-4000-8000-000000000078"
    static var credentials: [String: String] = [:]
    private static var steps: [String] = []
    private static var challenge: String?
    static var report: String { "ios_native " + steps.joined(separator: " ") }

    static func reset() { credentials = [:]; steps = []; challenge = nil }

    static func response(_ path: String, token: String?, method: String?, body: JSONObject?) throws -> JSONObject {
        switch path {
        case "/auth/device/start":
            guard body?["client_kind"] as? String == "ios_native",
                  body?["code_challenge_method"] as? String == "S256",
                  let proof = body?["code_challenge"] as? String else { throw invalid() }
            challenge = proof
            steps.append("start")
            return ["device_code": "fixture-native-device", "user_code": "TEST-0078",
                    "verification_uri_complete": RelaySite.current.origin + "/cloud/device?code=TEST-0078",
                    "expires_in": 600, "interval": 1]
        case "/auth/device/token":
            guard body?["device_code"] as? String == "fixture-native-device",
                  let verifier = body?["code_verifier"] as? String,
                  CloudNativeDeviceGrant(verifier: verifier).startBody["code_challenge"] as? String == challenge else { throw invalid() }
            steps.append("token")
            return ["access_token": "fixture-native-access", "refresh_token": "fixture-native-refresh",
                    "access_token_expires_at": ISO8601DateFormatter().string(from: .now.addingTimeInterval(3600)),
                    "client_kind": "ios_native", "workspace_id": workspace,
                    "scope": "cli:auth rth:read rth:sync rth:acquire owner-inbox:access"]
        case "/auth/whoami":
            steps.append("whoami")
            return ["user": ["name": "Native Fixture Person"],
                    "currentWorkspace": ["id": "00000000-0000-4000-8000-000000000001"]]
        case "/workspaces/\(workspace)/resolve":
            steps.append("resolve")
            return ["relaycastApiKey": "rk_live_fixturefixturefixture78", "name": "Native Fixture Workspace",
                    "urls": ["relaycastUrl": "https://relaycast.example"]]
        case "/workspaces/\(workspace)/messaging/identity/credential":
            steps.append("messaging")
            return ["identity": ["name": "ui-test-person", "token": "at_live_fixture_native78",
                                 "agentId": "a_ui-test-person", "relaycastUrl": "https://relaycast.example"]]
        case "/workspaces/\(workspace)/session-intel/work-groups":
            return ["contract": SessionWorkGroupsPage.version, "workspace": workspace,
                    "snapshotId": "fixture-fleet", "asOf": "2026-12-25T20:00:00Z",
                    "groups": [["id": "workspace-project", "summary": "Workspace fleet project", "memberCount": 1,
                                "members": [["session": ["source": "codex", "sessionId": "remote-work-session"],
                                             "displayName": "Remote machine work", "lifecycle": "working", "outcome": "unknown",
                                             "humanDecision": "none", "membershipEvidence": []]], "decisions": []]]]
        case "/workspaces/\(workspace)/skip/chat":
            guard token == "fixture-native-access", method == "POST",
                  let messages = body?["messages"] as? [JSONObject], messages.last?["role"] as? String == "user",
                  let agents = body?["agents"] as? [JSONObject], !agents.isEmpty,
                  let projects = body?["projects"] as? [JSONObject], !projects.isEmpty else { throw invalid() }
            if ProcessInfo.processInfo.arguments.contains("-RelayUITestOrchestratorDenied") {
                throw RelayAPIError(message: "Interactive person credential required", status: 403)
            }
            return ["message": "Workspace inference received \(messages.count) turns with fleet context.",
                    "references": [["sessionId": "remote-work-session", "source": "codex", "title": "Remote machine work"]], "actions": []]
        default:
            // Unknown Cloud calls fail locally; this fixture never contacts a server.
            throw RelayAPIError(message: "Offline native fixture has no route", status: 404)
        }
    }
    private static func invalid() -> RelayAPIError { RelayAPIError(message: "Invalid native fixture exchange") }
}
#endif
