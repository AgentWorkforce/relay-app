import Security
import CryptoKit
import XCTest
@testable import AgentRelayiPad

/// Answers the Cloud calls a saved sign-in makes, with invented values. Any
/// other request (Relaycast after pairing) gets a 404, so nothing leaves the
/// test host.
final class RepairCloudURLProtocol: URLProtocol {
    static let workspaceID = "0f1e2d3c-4b5a-4968-8778-695a4b3c2d1e"
    static let relaycast = "https://relaycast.example"
    static var resolutionRelaycastURL: String? = relaycast
    static var currentWorkspaceID = workspaceID
    static var nativeDeviceGrant = false
    static var badVerificationLink = false
    static var requests: [URLRequest] = []

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let path = request.url?.path ?? ""
        Self.requests.append(request)
        let body: [String: Any]?
        switch path {
        case "/cloud/api/v1/auth/device/start":
            body = ["device_code": "fixture-device-code", "user_code": "BCDF-GHJK",
                    "verification_uri_complete": (Self.badVerificationLink ? "https://untrusted.example.test" : RelaySite.current.apiOrigin)
                        + "/cloud/api/v1/auth/device/approve?user_code=BCDF-GHJK"
                        + (Self.nativeDeviceGrant ? "&client_kind=ios_native" : ""),
                    "expires_in": 600, "interval": 1]
        case "/cloud/api/v1/auth/device/token":
            var token: [String: Any] = ["access_token": "access-fixture", "refresh_token": "refresh-fixture",
                                       "access_token_expires_at": ISO8601DateFormatter().string(from: .now.addingTimeInterval(3600))]
            if Self.nativeDeviceGrant {
                token["client_kind"] = "ios_native"
                token["workspace_id"] = Self.workspaceID
            }
            body = token

        case "/cloud/api/v1/auth/whoami":
            body = ["user": ["name": "Fixture Person"], "currentWorkspace": ["id": Self.currentWorkspaceID]]
        case "/cloud/api/v1/workspaces/\(Self.workspaceID)/resolve":
            var resolution: [String: Any] = ["relaycastApiKey": "rk_live_fixturefixturefixture01",
                                             "name": "Fixture Workspace"]
            if let origin = Self.resolutionRelaycastURL {
                resolution["urls"] = ["relaycastUrl": origin]
            }
            body = resolution
        case "/cloud/api/v1/workspaces/\(Self.workspaceID)/messaging/identity/credential":
            body = ["identity": ["name": "fixture-person", "token": "at_live_fixture_new", "agentId": "agent-fixture",
                                 "relaycastUrl": Self.relaycast]]
        default:
            body = nil
        }
        let data = (try? JSONSerialization.data(withJSONObject: body ?? [:])) ?? Data()
        let response = HTTPURLResponse(url: request.url!, statusCode: body == nil ? 404 : 200, httpVersion: nil,
                                       headerFields: ["Content-Type": "application/json"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

/// Pairing again with another messaging identity in the same workspace, as
/// a saved Cloud sign-in finishes it: the session events of the old identity
/// leave memory and disk.
@MainActor
final class MessagingIdentityRepairTests: XCTestCase {
    private static var service: String { Bundle.main.bundleIdentifier! }
    private static let secureKeys = ["cloudRefreshToken", "cloudAccessToken", "cloudAccessExpiresAt", "agentToken",
                                     "messagingAgentID",
                                     "workspaceKey", "relaycastURL", "cloudPendingDeviceCode", "cloudPendingExpiresAt",
                                     "cloudPendingUserCode", "cloudPendingURL", "cloudPendingVerifier", "cloudPendingInterval",
                                     "cloudClientKind", "cloudGrantWorkspaceID"]
    private static let defaultsKeys = ["relay.messagingIdentitySource", "relay.workspaceID", "relay.mobileName",
                                       "relay.accountName", "relay.workspaceName", "relay.mobileIdentity"]
    private var savedSecure: [String: String?] = [:]
    private var savedDefaults: [String: Any?] = [:]

    private let agent = RelayAgent(relay: ["name": "builder", "status": "active",
                                           "metadata": ["session_id": "s1", "source": "relay-desktop"]])

    // The app's keychain item, written the way the app writes it (with the
    // simulator's fallback when the test host has no keychain entitlement).
    private func query(_ key: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: Self.service,
         kSecAttrAccount as String: key]
    }
    private func readSecure(_ key: String) -> String? {
        var item: CFTypeRef?
        var search = query(key)
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let status = SecItemCopyMatching(search as CFDictionary, &item)
        if status == errSecMissingEntitlement { return UserDefaults.standard.string(forKey: "relay.simulator.\(key)") }
        return (item as? Data).flatMap { String(data: $0, encoding: .utf8) }
    }
    private func writeSecure(_ value: String?, for key: String) {
        SecItemDelete(query(key) as CFDictionary)
        UserDefaults.standard.removeObject(forKey: "relay.simulator.\(key)")
        guard let value else { return }
        var item = query(key)
        item[kSecValueData as String] = Data(value.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        if SecItemAdd(item as CFDictionary, nil) == errSecMissingEntitlement {
            UserDefaults.standard.set(value, forKey: "relay.simulator.\(key)")
        }
    }

    override func setUp() async throws {
        RepairCloudURLProtocol.resolutionRelaycastURL = RepairCloudURLProtocol.relaycast
        RepairCloudURLProtocol.currentWorkspaceID = RepairCloudURLProtocol.workspaceID
        RepairCloudURLProtocol.nativeDeviceGrant = false
        RepairCloudURLProtocol.badVerificationLink = false
        RepairCloudURLProtocol.requests = []
        for key in Self.secureKeys { savedSecure.updateValue(readSecure(key), forKey: key) }
        for key in Self.defaultsKeys { savedDefaults.updateValue(UserDefaults.standard.object(forKey: key), forKey: key) }
        // A previously launched UI fixture must not make resumePendingSignIn
        // think this test's new credential is already fully paired.
        for key in Self.defaultsKeys { UserDefaults.standard.removeObject(forKey: key) }
        for key in Self.secureKeys { writeSecure(nil, for: key) }
        URLProtocol.registerClass(RepairCloudURLProtocol.self)
    }

    override func tearDown() async throws {
        URLProtocol.unregisterClass(RepairCloudURLProtocol.self)
        RepairCloudURLProtocol.resolutionRelaycastURL = RepairCloudURLProtocol.relaycast
        RepairCloudURLProtocol.currentWorkspaceID = RepairCloudURLProtocol.workspaceID
        RepairCloudURLProtocol.nativeDeviceGrant = false
        RepairCloudURLProtocol.badVerificationLink = false
        RepairCloudURLProtocol.requests = []
        for (key, value) in savedSecure { writeSecure(value, for: key) }
        for (key, value) in savedDefaults {
            if let value { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    func testASavedSignInWithAnotherIdentityClearsSessionEventsAndTheDiskCache() async {
        // Signed in to the same workspace under an older, device-made identity.
        let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(3_600))
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(expires, for: "cloudAccessExpiresAt")
        writeSecure("at_live_fixture_old", for: "agentToken")
        writeSecure(RepairCloudURLProtocol.relaycast, for: "relaycastURL")
        UserDefaults.standard.set("device", forKey: "relay.messagingIdentitySource")
        UserDefaults.standard.set(RepairCloudURLProtocol.workspaceID, forKey: "relay.workspaceID")

        let spy = SpySessionEventSnapshots()
        let client = RelayClient(sessionEventSnapshots: spy, sessionEventFetch: { _, _ in
            SessionEventPage(sessionID: "s1", events: [
                SessionEvent(key: .init(source: "fixture", machineID: "m", kind: "assistant", eventID: "e1"),
                             ts: Date(timeIntervalSince1970: 1_790_000_000), kind: "assistant",
                             actorRole: "assistant", content: "synthetic")
            ], nextCursor: nil)
        })
        // The workspace stays the same, so only the identity change can clear.
        client.cloudWorkspaceID = RepairCloudURLProtocol.workspaceID
        await client.refreshSessionEvents(for: agent)
        XCTAssertEqual(client.sessionEvents["s1"]?.events.count, 1)
        let clearsBefore = spy.removeAllCount

        await client.resumePendingSignIn()

        XCTAssertEqual(UserDefaults.standard.string(forKey: "relay.messagingIdentitySource"), "cloud")
        XCTAssertEqual(readSecure("agentToken"), "at_live_fixture_new", "the new identity was paired")
        XCTAssertEqual(client.cloudWorkspaceID, RepairCloudURLProtocol.workspaceID)
        XCTAssertTrue(client.sessionEvents.isEmpty, "the old identity's events left memory")
        XCTAssertEqual(spy.removeAllCount, clearsBefore + 1, "and the disk")
    }

    func testStagingUsesCredentialOriginWhenResolutionOmitsIt() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Staging build only") }
        RepairCloudURLProtocol.resolutionRelaycastURL = nil
        let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(3_600))
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(expires, for: "cloudAccessExpiresAt")

        let client = RelayClient()
        await client.resumePendingSignIn()

        XCTAssertEqual(client.signInFailures, 0)
        XCTAssertTrue(client.paired)
        XCTAssertEqual(readSecure("relaycastURL"), RepairCloudURLProtocol.relaycast)
    }

    func testProductionRejectsCredentialOnDifferentServerWhenResolutionOmitsOrigin() async throws {
        guard RelaySite.current == .production else { throw XCTSkip("Production build only") }
        RepairCloudURLProtocol.resolutionRelaycastURL = nil
        let expires = ISO8601DateFormatter().string(from: Date().addingTimeInterval(3_600))
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(expires, for: "cloudAccessExpiresAt")

        let client = RelayClient()
        await client.resumePendingSignIn()

        XCTAssertEqual(client.signInFailures, 1)
        XCTAssertFalse(client.paired)
        XCTAssertNil(readSecure("relaycastURL"))
    }

    func testStagingRequiresSavedRelaycastOriginToResumePairing() throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Staging build only") }
        writeSecure("rk_live_fixturefixturefixture01", for: "workspaceKey")
        XCTAssertFalse(RelayClient().paired)

        writeSecure("http://relaycast.example", for: "relaycastURL")
        XCTAssertFalse(RelayClient().paired)

        writeSecure(RepairCloudURLProtocol.relaycast, for: "relaycastURL")
        XCTAssertTrue(RelayClient().paired)
    }
    func testSavedNativeGrantKeepsApprovedWorkspaceWhenWhoamiSelectsAnother() async throws {
        RepairCloudURLProtocol.currentWorkspaceID = "00000000-0000-4000-8000-000000000001"
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(ISO8601DateFormatter().string(from: Date().addingTimeInterval(3600)), for: "cloudAccessExpiresAt")
        writeSecure("ios_native", for: "cloudClientKind")
        writeSecure(RepairCloudURLProtocol.workspaceID, for: "cloudGrantWorkspaceID")
        let client = RelayClient()
        await client.resumePendingSignIn()
        XCTAssertTrue(client.paired)
        XCTAssertEqual(client.signInFailures, 0)
        XCTAssertEqual(client.cloudWorkspaceID, RepairCloudURLProtocol.workspaceID)
    }

    func testNewStagingLegacyDeviceGrantCompletesMessagingWithoutInboxAuthority() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Staging build only") }
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertEqual(client.signInFailures, 0)
        XCTAssertTrue(client.paired)
        XCTAssertEqual(client.cloudWorkspaceID, RepairCloudURLProtocol.workspaceID)
        XCTAssertNil(readSecure("cloudClientKind"))
        XCTAssertNil(readSecure("cloudGrantWorkspaceID"))
        XCTAssertNil(readSecure("cloudPendingVerifier"))
        do {
            _ = try await client.loadApprovalInbox()
            XCTFail("A generic messaging credential must not authorize owner Inbox reads or decisions")
        } catch let error as OwnerApprovalFailure {
            XCTAssertTrue(error.requiresSignIn)
        }
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.contains("/delegates/inbox") == true })
    }

    func testNewNativeGrantPreservesWorkspaceAndPKCEThroughRedemption() async throws {
        RepairCloudURLProtocol.nativeDeviceGrant = true
        RepairCloudURLProtocol.currentWorkspaceID = "00000000-0000-4000-8000-000000000001"
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertTrue(client.paired)
        XCTAssertEqual(client.signInFailures, 0)
        XCTAssertEqual(client.cloudWorkspaceID, RepairCloudURLProtocol.workspaceID)
        XCTAssertEqual(readSecure("cloudClientKind"), "ios_native")
        XCTAssertEqual(readSecure("cloudGrantWorkspaceID"), RepairCloudURLProtocol.workspaceID)
        let requests = RepairCloudURLProtocol.requests
        let start = try XCTUnwrap(requests.first { $0.url?.path.hasSuffix("/device/start") == true })
        let token = try XCTUnwrap(requests.first { $0.url?.path.hasSuffix("/device/token") == true })
        func body(_ request: URLRequest) throws -> [String: Any] {
            var data = request.httpBody
            if data == nil, let stream = request.httpBodyStream {
                stream.open()
                defer { stream.close() }
                var buffer = [UInt8](repeating: 0, count: 1024)
                var collected = Data()
                while stream.hasBytesAvailable {
                    let count = stream.read(&buffer, maxLength: buffer.count)
                    if count <= 0 { break }
                    collected.append(contentsOf: buffer.prefix(count))
                }
                data = collected
            }
            return try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(data)) as? [String: Any])
        }
        let startBody = try body(start)
        let tokenBody = try body(token)
        let verifier = try XCTUnwrap(tokenBody["code_verifier"] as? String)
        XCTAssertEqual(startBody["client_kind"] as? String, "ios_native")
        XCTAssertEqual(startBody["code_challenge"] as? String,
                       CloudNativeDeviceGrant(verifier: verifier).startBody["code_challenge"] as? String)
        XCTAssertEqual(tokenBody["device_code"] as? String, "fixture-device-code")
    }

    func testUntrustedDeviceLinkStopsBeforePollingOrSavingCredentials() async throws {
        RepairCloudURLProtocol.badVerificationLink = true
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertEqual(client.signInFailures, 1)
        XCTAssertFalse(client.paired)
        XCTAssertEqual(client.error, "Cloud returned an invalid sign-in link")
        XCTAssertNil(readSecure("cloudAccessToken"))
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/device/token") == true })
    }

}
