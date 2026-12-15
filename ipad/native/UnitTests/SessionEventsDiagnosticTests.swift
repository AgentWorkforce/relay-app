import XCTest
import Security
@testable import AgentRelayiPad

final class SessionEventsDiagnosticTests: XCTestCase {
    func testOnlyFourValidatedScalarsCanBeRenderedOrCopied() {
        let safe = SessionEventsDiagnostic(workspaceID: "00000000-0000-4000-8000-000000000071",
            sessionID: "00000000-0000-4000-8000-000000000072", httpStatus: 403, decodedCount: 0)
        XCTAssertEqual(safe.text, "Workspace: 00000000-0000-4000-8000-000000000071\nSession: 00000000-0000-4000-8000-000000000072\nHTTP: 403\nDecoded events: 0")
        let malicious = SessionEventsDiagnostic(workspaceID: "TOKEN_TEST_ONLY", sessionID: "PRIVATE_LOG_TEXT", httpStatus: 99, decodedCount: -4)
        XCTAssertEqual(malicious.text, "Workspace: Unavailable\nSession: Unavailable\nHTTP: Not received\nDecoded events: 0")
        XCTAssertFalse(malicious.text.contains("TOKEN_TEST_ONLY"))
        XCTAssertFalse(malicious.text.contains("PRIVATE_LOG_TEXT"))
    }
}

private final class DiagnosticURLProtocol: URLProtocol {
    static var status = 206
    static var badBody = false
    static var failTransport = false
    static let session = "00000000-0000-4000-8000-000000000072"
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        guard request.url?.path.contains("/reflex/sessions/") == true else {
            client?.urlProtocol(self, didFailWithError: URLError(.unsupportedURL)); return
        }
        if Self.failTransport { client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet)); return }
        let body: JSONObject = Self.badBody ? ["error": "PRIVATE_LOG_TEXT TOKEN_TEST_ONLY"] : [
            "sessionId": Self.session, "events": [["eventId": "one", "kind": "assistant", "content": "PRIVATE_LOG_TEXT TOKEN_TEST_ONLY"]],
            "nextCursor": NSNull()
        ]
        let response = HTTPURLResponse(url: request.url!, statusCode: Self.status, httpVersion: nil, headerFields: ["Cache-Control": "no-store"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: try! JSONSerialization.data(withJSONObject: body))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() { }
}

@MainActor final class SessionEventsDiagnosticTransportTests: XCTestCase {
    private func query(_ key: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: Bundle.main.bundleIdentifier!, kSecAttrAccount as String: key]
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
        if SecItemAdd(item as CFDictionary, nil) == errSecMissingEntitlement { UserDefaults.standard.set(value, forKey: "relay.simulator.\(key)") }
    }
    func testActualGetStatusAndPerCallDecodedCountWithoutContentOrRefreshStatus() async {
        let keys = ["cloudAccessToken", "cloudAccessExpiresAt", "cloudRefreshToken"]
        let previous = keys.map { readSecure($0) }
        defer {
            for (key, value) in zip(keys, previous) { writeSecure(value, for: key) }
            URLProtocol.unregisterClass(DiagnosticURLProtocol.self)
        }
        URLProtocol.registerClass(DiagnosticURLProtocol.self)
        writeSecure("TOKEN_TEST_ONLY", for: "cloudAccessToken")
        writeSecure(Date().addingTimeInterval(3_600).ISO8601Format(), for: "cloudAccessExpiresAt")
        let agent = RelayAgent(relay: ["name": "builder", "metadata": ["session_id": DiagnosticURLProtocol.session]])
        for (status, bad, transport, expectedCount) in [(206, false, false, 1), (200, true, false, 0), (403, true, false, 0), (404, true, false, 0), (200, false, true, 0)] {
            DiagnosticURLProtocol.status = status
            DiagnosticURLProtocol.badBody = bad
            DiagnosticURLProtocol.failTransport = transport
            let client = RelayClient(sessionEventSnapshots: MemoryOnlySessionEventSnapshots())
            client.cloudWorkspaceID = "00000000-0000-4000-8000-000000000071"
            client.summaryCredentialReady = true
            await client.refreshSessionEvents(for: agent)
            let diagnostic = client.sessionEventDiagnostics[agent.sessionID]
            XCTAssertEqual(diagnostic?.httpStatus, transport ? nil : status)
            XCTAssertEqual(diagnostic?.decodedCount, expectedCount)
            XCTAssertFalse(diagnostic?.text.contains("TOKEN_TEST_ONLY") ?? true)
            XCTAssertFalse(diagnostic?.text.contains("PRIVATE_LOG_TEXT") ?? true)
            client.advanceSessionGeneration()
            XCTAssertTrue(client.sessionEventDiagnostics.isEmpty)
        }
    }
}
