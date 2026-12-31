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
    static var nativeBootstrapDenied = false
    static var tokenScope: String {
        let device = "cli:auth rth:read rth:sync rth:acquire"
        return nativeDeviceGrant ? (nativeBootstrapDenied ? "owner-inbox:access" : device + " owner-inbox:access") : device
    }
    static let sessionID = "00000000-0000-4000-8000-000000000001"
    static let revocation = "synthetic-revocation-only"
    static var logoutStatus = 204
    static var logoutOffline = false
    static var logoutDelay = false
    static var refreshDelay = false
    static var refreshIncludesProof = true
    static var deleteStatus = 204
    static var sessionsStatus = 200
    static var refreshRefused = false
    static var pushFailuresRemaining = 0
    static var inboxConfirms = false
    static var badVerificationLink = false
    static var requests: [URLRequest] = []

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let path = request.url?.path ?? ""
        Self.requests.append(request)
        if Self.logoutOffline, path == "/cloud/api/v1/auth/ios/logout" {
            client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
            return
        }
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
                                       "session_id": Self.sessionID, "revocation_token": Self.revocation,
                                       "access_token_expires_at": ISO8601DateFormatter().string(from: .now.addingTimeInterval(3600))]
            if Self.nativeDeviceGrant {
                token["client_kind"] = "ios_native"
                token["workspace_id"] = Self.workspaceID
                token["scope"] = Self.tokenScope
            }
            body = token

        case "/cloud/api/v1/workspaces/\(Self.workspaceID)/delegates/inbox":
            body = Self.inboxConfirms ? ["items": [], "truncated": false, "capabilities": ["owner_confirmation_v1":
                ["version": 1, "human_client_only": true, "max_age_seconds": 300]]] : ["items": [], "truncated": false]
        case "/cloud/api/v1/auth/ios/logout", "/cloud/api/v1/auth/ios/sessions/\(Self.sessionID)":
            body = [:]
        case "/cloud/api/v1/auth/ios/sessions":
            body = ["sessions": [["id": Self.sessionID, "client_kind": "ios_native", "client_name": "Synthetic iPhone",
                                   "created_at": "2026-12-31T10:00:00Z", "last_refreshed_at": NSNull(), "is_current": true]]]
        case "/cloud/api/v1/auth/token/refresh":
            var refreshed: [String: Any] = ["accessToken": "access-fixture-refreshed", "refreshToken": "refresh-fixture-rotated",
                    "scope": Self.tokenScope, "accessTokenExpiresAt": ISO8601DateFormatter().string(from: .now.addingTimeInterval(3600))]
            if Self.refreshIncludesProof {
                refreshed["revocationToken"] = Self.revocation
                refreshed["sessionId"] = Self.sessionID
            }
            body = refreshed
        case "/v1/agents", "/v1/nodes", "/v1/dm/conversations":
            body = ["data": []]
        case "/v1/mobile/push-device":
            body = [:]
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
        // A restricted backend still refuses bootstrap; the client must not bypass the denial.
        let forbidden = (Self.nativeBootstrapDenied && (path.hasSuffix("/resolve") || path.hasSuffix("/messaging/identity/credential"))) ||
            (Self.refreshRefused && path == "/cloud/api/v1/auth/token/refresh")
        let pushFailure = path == "/v1/mobile/push-device" && Self.pushFailuresRemaining > 0
        if pushFailure { Self.pushFailuresRemaining -= 1 }
        let payload: [String: Any] = forbidden ? ["error": "forbidden"] : (body ?? [:])
        let ordinaryStatus: Int = forbidden ? 403 : (pushFailure ? 503 : (body == nil ? 404 : 200))
        let status = path == "/cloud/api/v1/auth/ios/logout" ? Self.logoutStatus :
            (path == "/cloud/api/v1/auth/ios/sessions/\(Self.sessionID)" ? Self.deleteStatus :
                (path == "/cloud/api/v1/auth/ios/sessions" ? Self.sessionsStatus : ordinaryStatus))
        let data = (try? JSONSerialization.data(withJSONObject: payload)) ?? Data()
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil,
                                       headerFields: ["Content-Type": "application/json"])!
        let finish = { [self] in
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        }
        if (Self.refreshDelay && path == "/cloud/api/v1/auth/token/refresh") ||
            (Self.logoutDelay && path == "/cloud/api/v1/auth/ios/logout") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2, execute: finish)
        } else { finish() }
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
                                     "cloudClientKind", "cloudGrantWorkspaceID", "cloudRevocationToken", "cloudSessionID", "cloudPendingRevocations"]
    private static let defaultsKeys = ["relay.messagingIdentitySource", "relay.workspaceID", "relay.mobileName",
                                       "relay.accountName", "relay.workspaceName", "relay.mobileIdentity"]
    private var savedSecure: [String: String?] = [:]
    private var savedDefaults: [String: Any?] = [:]

    private let agent = RelayAgent(relay: ["name": "builder", "status": "active",
                                           "metadata": ["session_id": "s1", "source": "relay-desktop"]])

    private func body(_ request: URLRequest) throws -> [String: Any] {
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

    // The app's keychain item, including the simulator fallback.
    private func query(_ key: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: Self.service,
         kSecAttrAccount as String: key]
    }
    private func readSecure(_ key: String) -> String? {
        if ["cloudPendingRevocations", "cloudRevocationToken"].contains(key) { return RelayClient.revocationValueForTesting(key) }
        var item: CFTypeRef?
        var search = query(key)
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let status = SecItemCopyMatching(search as CFDictionary, &item)
        if status == errSecMissingEntitlement { return UserDefaults.standard.string(forKey: "relay.simulator.\(key)") }
        return (item as? Data).flatMap { String(data: $0, encoding: .utf8) }
    }
    private func writeSecure(_ value: String?, for key: String) {
        if ["cloudPendingRevocations", "cloudRevocationToken"].contains(key) { RelayClient.setRevocationValueForTesting(value, key: key); return }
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
        RelayClient.useMemoryRevocationStoreForTesting(true)
        RepairCloudURLProtocol.resolutionRelaycastURL = RepairCloudURLProtocol.relaycast
        RepairCloudURLProtocol.currentWorkspaceID = RepairCloudURLProtocol.workspaceID
        RepairCloudURLProtocol.nativeDeviceGrant = false
        RepairCloudURLProtocol.nativeBootstrapDenied = false
        RepairCloudURLProtocol.badVerificationLink = false
        RepairCloudURLProtocol.requests = []
        RepairCloudURLProtocol.refreshRefused = false
        RepairCloudURLProtocol.logoutStatus = 204
        RepairCloudURLProtocol.deleteStatus = 204
        RepairCloudURLProtocol.sessionsStatus = 200
        RepairCloudURLProtocol.logoutOffline = false
        RepairCloudURLProtocol.logoutDelay = false
        RepairCloudURLProtocol.refreshDelay = false
        RepairCloudURLProtocol.refreshIncludesProof = true
        RepairCloudURLProtocol.pushFailuresRemaining = 0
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
        RepairCloudURLProtocol.nativeBootstrapDenied = false
        RepairCloudURLProtocol.badVerificationLink = false
        RepairCloudURLProtocol.requests = []
        for (key, value) in savedSecure { writeSecure(value, for: key) }
        RelayClient.useMemoryRevocationStoreForTesting(false)
        for (key, value) in savedDefaults {
            if let value { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    private func savedDeviceSession(expired: Bool = false) -> RelayClient {
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(ISO8601DateFormatter().string(from: .now.addingTimeInterval(expired ? -10 : 3600)), for: "cloudAccessExpiresAt")
        writeSecure(RepairCloudURLProtocol.revocation, for: "cloudRevocationToken")
        writeSecure(RepairCloudURLProtocol.sessionID, for: "cloudSessionID")
        writeSecure("ios_native", for: "cloudClientKind")
        writeSecure(RepairCloudURLProtocol.workspaceID, for: "cloudGrantWorkspaceID")
        writeSecure("rk_live_fixturefixturefixture01", for: "workspaceKey")
        writeSecure("at_live_fixture_old", for: "agentToken")
        writeSecure(RepairCloudURLProtocol.relaycast, for: "relaycastURL")
        UserDefaults.standard.set(RepairCloudURLProtocol.workspaceID, forKey: "relay.workspaceID")
        UserDefaults.standard.set("cloud", forKey: "relay.messagingIdentitySource")
        return RelayClient()
    }

    func testSignOutRevokesOnlyWithLogoutCredentialAndWipesKeychain() async throws {
        let client = savedDeviceSession()
        await client.signOut()
        let request = try XCTUnwrap(RepairCloudURLProtocol.requests.first { $0.url?.path.hasSuffix("/auth/ios/logout") == true })
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(try body(request)["revocation_token"] as? String, RepairCloudURLProtocol.revocation)
        XCTAssertNil(try body(request)["token"])
        for key in Self.secureKeys { XCTAssertNil(readSecure(key), key) }
        XCTAssertFalse(client.paired)
    }

    func testOfflineSignOutRetainsOnlySecureRevocationProofThenRetriesWhileSignedOut() async throws {
        let client = savedDeviceSession()
        RepairCloudURLProtocol.logoutOffline = true
        await client.signOut()
        XCTAssertFalse(client.paired)
        for key in Self.secureKeys where key != "cloudPendingRevocations" { XCTAssertNil(readSecure(key), key) }
        XCTAssertEqual(client.pendingRevocationsForTesting, [RepairCloudURLProtocol.revocation])
        XCTAssertNil(UserDefaults.standard.string(forKey: "relay.simulator.cloudPendingRevocations"))
        RepairCloudURLProtocol.logoutOffline = false
        await RelayClient().checkConnection()
        XCTAssertTrue(client.pendingRevocationsForTesting.isEmpty)
    }

    func testUnknownLogoutEndpointRetainsProofAndRetryOnResumeClearsIt() async throws {
        let client = savedDeviceSession()
        RepairCloudURLProtocol.logoutStatus = 404
        await client.signOut()
        XCTAssertEqual(client.pendingRevocationsForTesting.count, 1, "404 may mean this server has not implemented stable logout")
        RepairCloudURLProtocol.logoutStatus = 204
        await RelayClient().resumePendingSignIn()
        XCTAssertTrue(client.pendingRevocationsForTesting.isEmpty)
    }

    func testSignOutDuringRefreshCannotRestoreCredentials() async throws {
        let client = savedDeviceSession(expired: true)
        RepairCloudURLProtocol.refreshDelay = true
        let read = Task { try? await client.loadDeviceSessions() }
        while !RepairCloudURLProtocol.requests.contains(where: { $0.url?.path.hasSuffix("/auth/token/refresh") == true }) { await Task.yield() }
        await client.signOut()
        _ = await read.value
        XCTAssertFalse(client.paired)
        for key in Self.secureKeys { XCTAssertNil(readSecure(key), key) }
        XCTAssertTrue(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/auth/ios/logout") == true })
    }

    func testDevicesListMarksCurrentAndRevokeClearsLocalSession() async throws {
        let client = savedDeviceSession()
        let sessions = try await client.loadDeviceSessions()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(try XCTUnwrap(sessions.first).is_current)
        XCTAssertNil(sessions.first?.last_refreshed_at)
        try await client.revokeDeviceSession(XCTUnwrap(sessions.first))
        XCTAssertFalse(client.paired)
        XCTAssertNil(readSecure("agentToken"))
        XCTAssertTrue(RepairCloudURLProtocol.requests.contains { $0.httpMethod == "DELETE" && $0.url?.path.hasSuffix(RepairCloudURLProtocol.sessionID) == true })
    }

    func testFailedDeviceRevocationDoesNotClaimSignOut() async throws {
        let client = savedDeviceSession()
        let sessions = try await client.loadDeviceSessions()
        RepairCloudURLProtocol.deleteStatus = 404
        do { try await client.revokeDeviceSession(XCTUnwrap(sessions.first)); XCTFail("Should refuse unknown session") }
        catch { XCTAssertTrue(client.paired) }
        XCTAssertNotNil(readSecure("agentToken"))
    }

    func testSignOutJoinsAnAlreadyRunningRevocationDrain() async {
        let client = savedDeviceSession()
        writeSecure("[\"synthetic-older-logout\"]", for: "cloudPendingRevocations")
        RepairCloudURLProtocol.logoutDelay = true
        let retry = Task { await client.retryPendingRevocations() }
        while !RepairCloudURLProtocol.requests.contains(where: { $0.url?.path.hasSuffix("/auth/ios/logout") == true }) { await Task.yield() }
        await client.signOut()
        await retry.value
        XCTAssertFalse(client.paired)
        XCTAssertTrue(client.pendingRevocationsForTesting.isEmpty)
        XCTAssertEqual(RepairCloudURLProtocol.requests.filter { $0.url?.path.hasSuffix("/auth/ios/logout") == true }.count, 2)
    }

    func testLaterRefreshOmissionPreservesLogoutCredential() async throws {
        let client = savedDeviceSession(expired: true)
        RepairCloudURLProtocol.refreshIncludesProof = false
        _ = try await client.loadDeviceSessions()
        XCTAssertEqual(readSecure("cloudRevocationToken"), RepairCloudURLProtocol.revocation)
        XCTAssertEqual(readSecure("cloudSessionID"), RepairCloudURLProtocol.sessionID)
    }

    func testFirstUpgradedRefreshPersistsCamelCaseLogoutProof() async throws {
        let client = savedDeviceSession(expired: true)
        writeSecure(nil, for: "cloudRevocationToken")
        writeSecure(nil, for: "cloudSessionID")
        _ = try await client.loadDeviceSessions()
        XCTAssertEqual(readSecure("cloudRevocationToken"), RepairCloudURLProtocol.revocation)
        XCTAssertEqual(readSecure("cloudSessionID"), RepairCloudURLProtocol.sessionID)
        await client.signOut()
        XCTAssertTrue(client.pendingRevocationsForTesting.isEmpty)
        XCTAssertTrue(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/auth/ios/logout") == true })
    }

    func testSignOutDuringFirstUpgradedRefreshRevokesRecoveredProof() async {
        let client = savedDeviceSession(expired: true)
        writeSecure(nil, for: "cloudRevocationToken")
        RepairCloudURLProtocol.refreshDelay = true
        let read = Task { try? await client.loadDeviceSessions() }
        while !RepairCloudURLProtocol.requests.contains(where: { $0.url?.path.hasSuffix("/auth/token/refresh") == true }) { await Task.yield() }
        await client.signOut()
        _ = await read.value
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/auth/token/revoke") == true },
                       "The recovered dedicated credential takes precedence over the legacy refresh-token fallback")
        XCTAssertFalse(client.paired)
        for key in Self.secureKeys { XCTAssertNil(readSecure(key), key) }
        XCTAssertTrue(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/auth/ios/logout") == true })
    }

    func testOlderServerReportsUnavailableWithoutBreakingMessaging() async {
        let client = savedDeviceSession()
        RepairCloudURLProtocol.sessionsStatus = 404
        do { _ = try await client.loadDeviceSessions(); XCTFail("Should report unavailable") }
        catch { XCTAssertEqual(error.localizedDescription, "Device management is not available on this server yet.") }
        XCTAssertTrue(client.paired)
        XCTAssertNotNil(readSecure("agentToken"))
        await client.signOut()
        XCTAssertFalse(client.paired)
        XCTAssertNil(readSecure("agentToken"))
    }

    func testReplacementSignInRevokesPreviousSessionWithoutRevokingNewOne() async throws {
        let client = savedDeviceSession()
        writeSecure("older-refresh-fixture", for: "cloudRefreshToken")
        writeSecure("older-revocation-only", for: "cloudRevocationToken")
        RepairCloudURLProtocol.nativeDeviceGrant = true
        await client.beginSignIn()
        let requests = RepairCloudURLProtocol.requests.filter { $0.url?.path.hasSuffix("/auth/ios/logout") == true }
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(try body(XCTUnwrap(requests.first))["revocation_token"] as? String, "older-revocation-only")
        XCTAssertEqual(readSecure("cloudRevocationToken"), RepairCloudURLProtocol.revocation)
        XCTAssertEqual(readSecure("cloudRefreshToken"), "refresh-fixture")
        XCTAssertTrue(client.paired)
    }

    func testResumingSameSessionDoesNotRevokeIt() async {
        let client = savedDeviceSession()
        UserDefaults.standard.removeObject(forKey: "relay.messagingIdentitySource")
        await client.resumePendingSignIn()
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/auth/ios/logout") == true })
        XCTAssertEqual(readSecure("cloudRevocationToken"), RepairCloudURLProtocol.revocation)
        XCTAssertTrue(client.paired)
    }

    func testLegacySignOutUsesExistingRevokeAndAcceptsAlreadyRevoked404() async throws {
        let client = savedDeviceSession()
        writeSecure(nil, for: "cloudRevocationToken")
        await client.signOut()
        let request = try XCTUnwrap(RepairCloudURLProtocol.requests.first { $0.url?.path.hasSuffix("/auth/token/revoke") == true })
        XCTAssertEqual(try body(request)["token"] as? String, "refresh-fixture")
        XCTAssertFalse(client.paired)
        XCTAssertTrue(client.pendingRevocationsForTesting.isEmpty)
    }

    func testRemotelyRevokedRefreshFullyClearsLocalSession() async {
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure("rk_live_fixturefixturefixture01", for: "workspaceKey")
        writeSecure("at_live_fixture_old", for: "agentToken")
        writeSecure(RepairCloudURLProtocol.relaycast, for: "relaycastURL")
        writeSecure("agent-fixture", for: "messagingAgentID")
        UserDefaults.standard.set(RepairCloudURLProtocol.workspaceID, forKey: "relay.workspaceID")
        UserDefaults.standard.set("cloud", forKey: "relay.messagingIdentitySource")
        RepairCloudURLProtocol.refreshRefused = true
        defer { RepairCloudURLProtocol.refreshRefused = false }
        let client = RelayClient()
        _ = try? await client.loadDeviceSessions()
        XCTAssertFalse(client.paired)
        XCTAssertFalse(client.connected)
        XCTAssertNil(client.cloudWorkspaceID)
        for key in Self.secureKeys { XCTAssertNil(readSecure(key), key) }
        XCTAssertFalse(RelayClient().paired, "Relaunch cannot restore revoked messaging credentials")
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
        RepairCloudURLProtocol.nativeDeviceGrant = true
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

    private func nativeInboxClient() async -> RelayClient {
        RepairCloudURLProtocol.nativeDeviceGrant = true
        RepairCloudURLProtocol.inboxConfirms = true
        addTeardownBlock { RepairCloudURLProtocol.inboxConfirms = false }
        writeSecure("refresh-fixture", for: "cloudRefreshToken")
        writeSecure("access-fixture", for: "cloudAccessToken")
        writeSecure(ISO8601DateFormatter().string(from: Date().addingTimeInterval(3600)), for: "cloudAccessExpiresAt")
        writeSecure("ios_native", for: "cloudClientKind")
        writeSecure(RepairCloudURLProtocol.workspaceID, for: "cloudGrantWorkspaceID")
        let client = RelayClient()
        await client.resumePendingSignIn()
        XCTAssertTrue(client.paired)
        return client
    }
    func testRenewingTheAccessTokenVoidsCardsButKeepsTheOwner() async throws {
        let client = await nativeInboxClient()
        let scope = client.approvalScope, owner = client.approvalOwner
        writeSecure(ISO8601DateFormatter().string(from: Date().addingTimeInterval(10)), for: "cloudAccessExpiresAt")
        _ = try? await client.loadApprovalInbox()
        XCTAssertEqual(readSecure("cloudAccessToken"), "access-fixture-refreshed")
        XCTAssertNotEqual(client.approvalScope, scope)
        XCTAssertEqual(client.approvalOwner, owner)
        client.advanceSessionGeneration()
        XCTAssertNotEqual(client.approvalOwner, owner)
    }
    func testACancelledRefreshDoesNotBlockTheNextDecision() async throws {
        let client = await nativeInboxClient()
        _ = try await client.loadApprovalInbox()
        let refresh = Task { try await client.loadApprovalInbox() }
        refresh.cancel()
        _ = try? await refresh.value
        let stamp = ISO8601DateFormatter()
        let item = try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: [
            "kind": "approval", "request_id": "apq_testapproval", "status": "pending", "requester": ["agent_id": "a", "name": "planner"],
            "created_at": stamp.string(from: .now), "action_digest": String(repeating: "b", count: 64), "single_use": true,
            "actions": [["class": "merge", "target": "demo/repo#12"]]])
        do { _ = try await client.prepareApproval(item, decision: .approve, answer: nil, choiceIDs: nil); XCTFail("The fixture has no such route") }
        catch OwnerApprovalFailure.http(let status) { XCTAssertEqual(status, 404, "The request reached the server") }
    }

    func testFreshNativeExchangeCannotDowngradeToLegacyMessaging() async throws {
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertEqual(client.signInFailures, 1)
        XCTAssertFalse(client.paired)
        XCTAssertNil(readSecure("cloudAccessToken"))
        XCTAssertNil(readSecure("cloudClientKind"))
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/resolve") == true })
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
        XCTAssertTrue(client.canLoadSummaries)
        XCTAssertEqual(readSecure("workspaceKey"), "rk_live_fixturefixturefixture01")
        XCTAssertEqual(readSecure("agentToken"), "at_live_fixture_new")
        XCTAssertEqual(readSecure("relaycastURL"), RepairCloudURLProtocol.relaycast)
        let inbox = try await client.loadApprovalInbox()
        XCTAssertTrue(inbox.items.isEmpty)
        let requests = RepairCloudURLProtocol.requests
        let start = try XCTUnwrap(requests.first { $0.url?.path.hasSuffix("/device/start") == true })
        let token = try XCTUnwrap(requests.first { $0.url?.path.hasSuffix("/device/token") == true })
        let startBody = try body(start)
        let tokenBody = try body(token)
        let verifier = try XCTUnwrap(tokenBody["code_verifier"] as? String)
        XCTAssertTrue(requests.contains { $0.url?.path == "/cloud/api/v1/workspaces/\(RepairCloudURLProtocol.workspaceID)/resolve" })
        XCTAssertTrue(requests.contains { $0.url?.path == "/cloud/api/v1/workspaces/\(RepairCloudURLProtocol.workspaceID)/messaging/identity/credential" })
        XCTAssertEqual(startBody["client_kind"] as? String, "ios_native")
        XCTAssertEqual(startBody["code_challenge_method"] as? String, "S256")
        XCTAssertEqual(startBody["code_challenge"] as? String,
                       CloudNativeDeviceGrant(verifier: verifier).startBody["code_challenge"] as? String)
        XCTAssertEqual(tokenBody["device_code"] as? String, "fixture-device-code")
    }

    func testNativeFullSessionResumesMessagingAndKeepsGrantBinding() async throws {
        RepairCloudURLProtocol.nativeDeviceGrant = true
        writeSecure("old-workspace-key", for: "workspaceKey")
        writeSecure("old-messaging-token", for: "agentToken")
        writeSecure(RepairCloudURLProtocol.relaycast, for: "relaycastURL")
        let client = RelayClient()
        client.relayAgents = [agent]
        client.conversations = [agent]
        await client.beginSignIn()
        XCTAssertEqual(client.signInFailures, 0)
        XCTAssertTrue(client.paired)
        XCTAssertTrue(client.relayAgents.isEmpty)
        XCTAssertTrue(client.conversations.isEmpty)
        XCTAssertEqual(readSecure("workspaceKey"), "rk_live_fixturefixturefixture01")
        XCTAssertEqual(readSecure("agentToken"), "at_live_fixture_new")
        XCTAssertEqual(readSecure("relaycastURL"), RepairCloudURLProtocol.relaycast)

        RepairCloudURLProtocol.requests = []
        writeSecure(ISO8601DateFormatter().string(from: .distantPast), for: "cloudAccessExpiresAt")
        let resumed = RelayClient()
        XCTAssertTrue(resumed.paired, "the full native session persists its workspace key")
        await resumed.checkConnection()
        await resumed.resumePendingSignIn()
        await resumed.refresh()
        await resumed.registerPushToken("fixture-apns-token")
        XCTAssertTrue(resumed.paired)
        XCTAssertTrue(resumed.canLoadSummaries)
        XCTAssertEqual(readSecure("cloudRefreshToken"), "refresh-fixture-rotated")
        XCTAssertEqual(readSecure("cloudGrantWorkspaceID"), RepairCloudURLProtocol.workspaceID)
        XCTAssertNil(resumed.error)
        XCTAssertEqual(resumed.cloudWorkspaceID, RepairCloudURLProtocol.workspaceID)
        let inbox = try await resumed.loadApprovalInbox()
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/resolve") == true }, "a complete session reuses its workspace credential")
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/messaging/identity/credential") == true })
        let push = try XCTUnwrap(RepairCloudURLProtocol.requests.first { $0.url?.path == "/v1/mobile/push-device" })
        XCTAssertEqual(push.value(forHTTPHeaderField: "Authorization"), "Bearer at_live_fixture_new")
        XCTAssertEqual(push.httpMethod, "PUT")
        let registration = try body(push)
        XCTAssertEqual(registration["device_token"] as? String, "fixture-apns-token")
        XCTAssertEqual(registration["apns_topic"] as? String, Bundle.main.bundleIdentifier)
        #if RELAY_STAGING
        XCTAssertEqual(registration["apns_topic"] as? String, "com.agentworkforce.relayipad.alpha")
        #endif
        XCTAssertEqual(registration["environment"] as? String, "sandbox")

    }

    func testNativePushRegistrationRetriesFailureAndDeduplicatesSuccess() async throws {
        RepairCloudURLProtocol.nativeDeviceGrant = true
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertTrue(client.paired)
        RepairCloudURLProtocol.requests = []
        RepairCloudURLProtocol.refreshRefused = false
        RepairCloudURLProtocol.logoutStatus = 204
        RepairCloudURLProtocol.deleteStatus = 204
        RepairCloudURLProtocol.sessionsStatus = 200
        RepairCloudURLProtocol.logoutOffline = false
        RepairCloudURLProtocol.logoutDelay = false
        RepairCloudURLProtocol.refreshDelay = false
        RepairCloudURLProtocol.refreshIncludesProof = true
        RepairCloudURLProtocol.pushFailuresRemaining = 1
        await client.registerPushToken("retry-apns-token")
        await client.registerPushToken("retry-apns-token")
        let uploaded = RepairCloudURLProtocol.requests.filter { $0.url?.path == "/v1/mobile/push-device" }
        XCTAssertEqual(uploaded.count, 2, "a failed upload must not mark the token registered")
        await client.registerPushToken("retry-apns-token")
        XCTAssertEqual(RepairCloudURLProtocol.requests.filter { $0.url?.path == "/v1/mobile/push-device" }.count, 2,
                       "a successful upload suppresses duplicates")
        for request in uploaded {
            XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer at_live_fixture_new")
            XCTAssertEqual(try body(request)["device_token"] as? String, "retry-apns-token")
        }
    }

    func testNativeBootstrapRefusalDoesNotClaimAFullSession() async throws {
        RepairCloudURLProtocol.nativeDeviceGrant = true
        RepairCloudURLProtocol.nativeBootstrapDenied = true
        let client = RelayClient()
        await client.beginSignIn()
        XCTAssertFalse(client.paired)
        XCTAssertEqual(client.signInFailures, 1)
        XCTAssertNil(readSecure("workspaceKey"))
        XCTAssertFalse(RepairCloudURLProtocol.requests.contains { $0.url?.path.hasSuffix("/messaging/identity/credential") == true })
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
