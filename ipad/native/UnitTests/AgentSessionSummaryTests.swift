import XCTest
@testable import AgentRelayiPad

final class AgentSessionSummaryTests: XCTestCase {
    private let workspace = "00000000-0000-4000-8000-000000000084"
    static let ready: JSONObject = ["summary": ["status": "ready", "kind": "short",
        "summary": "Fixed session summaries.", "model": "recorded-model",
        "builtAt": "2026-12-25T10:00:00Z", "state": NSNull()]]

    func testControlURLHasWorkspacePrefixSourceAndShortKindOnly() throws {
        let path = try XCTUnwrap(AgentSessionSummary.path(workspaceID: workspace,
            sessionID: "session/a?#%", source: "a+b c", site: .staging))
        XCTAssertEqual(path, "/workspaces/\(workspace)/sessions/session%2Fa%3F%23%25/summary?source=a%2Bb%20c&kind=short")
        XCTAssertEqual(RelaySite.staging.cloudAPI + path,
            "https://api.public-staging.agentrelay.com/cloud/api/v1" + path)
        XCTAssertEqual(SessionSummaryRequest.path(sessionID: "s", workspaceID: workspace, source: "codex", kind: .short, site: .staging),
                       AgentSessionSummary.path(workspaceID: workspace, sessionID: "s", source: "codex", site: .staging))
        XCTAssertNil(SessionSummaryRequest.path(sessionID: "s", workspaceID: workspace, source: "codex", kind: .long, site: .staging))
        XCTAssertNil(AgentSessionSummary.path(workspaceID: "invalid", sessionID: "s", source: "codex", site: .staging))
        XCTAssertNil(AgentSessionSummary.path(workspaceID: workspace, sessionID: "", source: "codex", site: .staging))
        XCTAssertNil(AgentSessionSummary.path(workspaceID: workspace, sessionID: "s", source: nil, site: .staging))
    }

    func testCanonicalSourceWinsAndClaudeHarnessUsesHistorySource() {
        XCTAssertEqual(AgentSessionSummary.source(canonical: "stored-provider", harness: "codex"), "stored-provider")
        XCTAssertEqual(AgentSessionSummary.source(canonical: nil, harness: "claudecode"), "claude")
        XCTAssertEqual(AgentSessionSummary.source(canonical: nil, harness: "codex"), "codex")
        XCTAssertNil(AgentSessionSummary.source(canonical: "—", harness: ""))
    }

    @MainActor func testControlRecordedSummaryShowsWithoutInventingATitle() throws {
        let overview = try AgentSessionSummary.decode(Self.ready, sessionID: "s", site: .staging)
        XCTAssertEqual(overview.status, .completed)
        XCTAssertEqual(overview.title, "")
        XCTAssertEqual(overview.description, "Fixed session summaries.")
        XCTAssertTrue(overview.hasSummary)
        XCTAssertEqual(RelayClient.rowSummary(from: Self.ready, sessionID: "s", site: .staging),
                       AgentRowSummary(line: "Fixed session summaries."))
        var titled = Self.ready
        titled["title"] = "Recorded title"
        XCTAssertEqual(try AgentSessionSummary.decode(titled, sessionID: "s", site: .staging).title, "Recorded title")
    }

    func testEmptyAndUnsupportedAreNotMissingSessionsAndMalformedIsAFailure() throws {
        let summaries: [JSONObject] = [["status": "empty", "kind": "short", "state": NSNull()], ["status": "unsupported"]]
        for summary in summaries {
            let overview = try AgentSessionSummary.decode(["summary": summary], sessionID: "s", site: .staging)
            XCTAssertEqual(overview.status, .idle)
            XCTAssertFalse(overview.hasSummary)
        }
        let malformed: [JSONObject] = [[:], ["summary": "old text"],
            ["summary": ["status": "ready", "kind": "long", "summary": "Wrong kind"]]]
        for response in malformed {
            XCTAssertThrowsError(try AgentSessionSummary.decode(response, sessionID: "s", site: .staging))
        }
    }

    func testProductionRetainsLegacyAnalysisRouteWithoutRequiringSource() {
        XCTAssertEqual(AgentSessionSummary.path(workspaceID: workspace, sessionID: "s", source: nil, site: .production),
                       "/workspaces/\(workspace)/reflex/sessions/s/analysis")
    }

    func testControlErrorCodeIsPreserved() {
        XCTAssertEqual(RelayErrorBody.identifiers(in: ["error": "not_found", "message": "Route not found"]).code, "not_found")
        XCTAssertEqual(RelayErrorBody.identifiers(in: ["error": "session_not_found"]).code, "session_not_found")
    }
}
