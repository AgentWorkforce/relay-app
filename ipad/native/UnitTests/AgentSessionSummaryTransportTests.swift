import XCTest
import Security
import Combine
@testable import AgentRelayiPad

private final class SummaryContractURLProtocol: URLProtocol {
    static var status = 200
    static var body: JSONObject = AgentSessionSummaryTests.ready
    static var requests: [URLRequest] = []
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        Self.requests.append(request)
        let response = HTTPURLResponse(url: request.url!, statusCode: Self.status, httpVersion: nil,
                                       headerFields: ["Cache-Control": "no-store"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: try! JSONSerialization.data(withJSONObject: Self.body))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() { }
}

@MainActor final class AgentSessionSummaryTransportTests: XCTestCase {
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

    private var previous: [String?] = []
    private let keys = ["cloudAccessToken", "cloudAccessExpiresAt", "cloudRefreshToken"]
    private let workspace = "00000000-0000-4000-8000-000000000084"
    private var agent: RelayAgent {
        RelayAgent(relay: ["name": "summary-worker", "metadata": ["session_id": "summary-session", "harness": "claudecode"]])
    }
    override func setUp() async throws {
        previous = keys.map { readSecure($0) }
        URLProtocol.registerClass(SummaryContractURLProtocol.self)
        writeSecure("TOKEN_TEST_ONLY", for: "cloudAccessToken")
        writeSecure(Date().addingTimeInterval(3600).ISO8601Format(), for: "cloudAccessExpiresAt")
        SummaryContractURLProtocol.requests = []
        SummaryContractURLProtocol.status = 200
        SummaryContractURLProtocol.body = AgentSessionSummaryTests.ready
    }
    override func tearDown() async throws {
        for (key, value) in zip(keys, previous) { writeSecure(value, for: key) }
        URLProtocol.unregisterClass(SummaryContractURLProtocol.self)
    }
    private func makeClient() -> RelayClient {
        let client = RelayClient(sessionEventSnapshots: MemoryOnlySessionEventSnapshots())
        client.cloudWorkspaceID = workspace
        client.summaryCredentialReady = true
        return client
    }
    private func assertControlGET(_ request: URLRequest, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(request.httpMethod, "GET", file: file, line: line)
        XCTAssertEqual(request.url?.absoluteString,
            RelaySite.staging.cloudAPI + "/workspaces/\(workspace)/sessions/summary-session/summary?source=claude&kind=short",
            file: file, line: line)
        XCTAssertNil(request.httpBody, file: file, line: line)
    }
    func testOverviewAndGenerateUseTheSupportedContractForConfiguredSite() async throws {
        if RelaySite.current == .production {
            SummaryContractURLProtocol.body = ["sessionId": agent.sessionID, "requests": [JSONObject](),
                "analyses": [["id": "saved", "sessionId": agent.sessionID, "status": "completed",
                    "result": ["brief": ["title": "Summary title", "description": "Fixed session summaries."]]]]]
        }
        let client = makeClient()
        await client.loadSummary(for: agent)
        XCTAssertEqual(client.summaries[agent.sessionID]?.description, "Fixed session summaries.")
        await client.requestSummary(for: agent)
        if RelaySite.current == .staging {
            XCTAssertEqual(SummaryContractURLProtocol.requests.count, 2)
            for request in SummaryContractURLProtocol.requests { assertControlGET(request) }
        } else {
            XCTAssertEqual(SummaryContractURLProtocol.requests.map(\.httpMethod), ["GET", "POST", "GET"])
            for request in SummaryContractURLProtocol.requests {
                XCTAssertEqual(request.url?.absoluteString,
                    RelaySite.production.cloudAPI + "/workspaces/\(workspace)/reflex/sessions/summary-session/analysis")
            }
        }
    }
    func testVisibleRowUsesTheSameControlContract() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Control transport applies to the Alpha scheme") }
        let client = makeClient()
        let loaded = expectation(description: "row summary loaded")
        let observation = client.$rowSummaries.filter { $0[self.agent.sessionID]?.line == "Fixed session summaries." }
            .prefix(1).sink { _ in loaded.fulfill() }
        client.rowAppeared(agent)
        await fulfillment(of: [loaded], timeout: 3)
        client.rowDisappeared(agent)
        withExtendedLifetime(observation) { }
        XCTAssertEqual(SummaryContractURLProtocol.requests.count, 1)
        if let request = SummaryContractURLProtocol.requests.first { assertControlGET(request) }
    }
    private func makeSessionSummaryClient() throws -> RelayClient {
        let client = makeClient()
        client.noteSummarySearchResult(try XCTUnwrap(SummarySearchResult([
            "sessionId": agent.sessionID, "source": "claude", "summary": "Recorded summary",
            "sessionURL": "https://agentrelay.com/sessions/summary-session",
        ])))
        return client
    }
    func testSecondaryRoute404KeepsRetryAndRefetchesWithoutWaitingForCacheExpiry() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Control transport applies to the Alpha scheme") }
        for code in ["not_found", "", "session_not_found"] {
            let client = try makeSessionSummaryClient()
            SummaryContractURLProtocol.requests = []
            SummaryContractURLProtocol.status = 404
            SummaryContractURLProtocol.body = ["error": code, "message": "Route not found"]
            await client.loadSessionSummary(for: agent)
            XCTAssertEqual(client.sessionSummaryState(for: agent.sessionID), .unavailable, code)
            XCTAssertEqual(SummaryContractURLProtocol.requests.count, 1)

            SummaryContractURLProtocol.status = 200
            SummaryContractURLProtocol.body = AgentSessionSummaryTests.ready
            // A normal load must retry immediately, even without force or a new revision.
            await client.loadSessionSummary(for: agent)
            XCTAssertEqual(SummaryContractURLProtocol.requests.count, 2)
            XCTAssertEqual(client.sessionSummaryState(for: agent.sessionID),
                           .ready(text: "Fixed session summaries.", isShort: true))
            for request in SummaryContractURLProtocol.requests { assertControlGET(request) }
        }
    }
    func testSecondaryExplicitMissingSession404HidesAndCachesTheSection() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Control transport applies to the Alpha scheme") }
        let client = try makeSessionSummaryClient()
        SummaryContractURLProtocol.status = 404
        SummaryContractURLProtocol.body = ["error": "session_not_found", "message": "Session not found"]
        await client.loadSessionSummary(for: agent)
        XCTAssertEqual(client.sessionSummaryState(for: agent.sessionID), .hidden)
        await client.loadSessionSummary(for: agent)
        XCTAssertEqual(SummaryContractURLProtocol.requests.count, 1)
    }
    func testRoute404ClearsStaleMissingSessionStateAndKeepsRefreshAvailable() async throws {
        guard RelaySite.current == .staging else { throw XCTSkip("Control transport applies to the Alpha scheme") }
        let client = makeClient()
        SummaryContractURLProtocol.status = 404
        SummaryContractURLProtocol.body = ["error": "session_not_found", "message": "Session not found"]
        await client.loadSummary(for: agent)
        XCTAssertTrue(client.sessionsMissingFromHistory.contains(agent.sessionID))
        SummaryContractURLProtocol.body = ["error": "not_found", "message": "Route not found"]
        await client.requestSummary(for: agent)
        XCTAssertFalse(client.sessionsMissingFromHistory.contains(agent.sessionID))
        XCTAssertEqual(client.summaries[agent.sessionID]?.status, .failed)
        XCTAssertTrue(AgentOverviewState.offersGenerate(hasSessionID: true, canLoadSummaries: true,
            missingFromHistory: client.sessionsMissingFromHistory.contains(agent.sessionID)))
    }
}
