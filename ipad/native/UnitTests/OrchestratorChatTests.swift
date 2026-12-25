import XCTest
@testable import AgentRelayiPad

final class OrchestratorChatTests: XCTestCase {
    private let workspace = "C6F63F49-89FA-4364-8345-5ABB6811F006"
    private var empty: OrchestratorChat.Context { .init(agents: [], projects: []) }

    func testEndpointAndBearerRequestContract() throws {
        let path = try OrchestratorChat.path(workspaceID: workspace)
        XCTAssertEqual(path, "/workspaces/c6f63f49-89fa-4364-8345-5abb6811f006/skip/chat")
        XCTAssertThrowsError(try OrchestratorChat.path(workspaceID: "../foreign"))
        let body = try OrchestratorChat.body(turns: [.init(role: "user", content: "Check my fleet")], context: empty, timezone: "Europe/Oslo")
        let request = try RelayRequestSpec(url: URL(string: RelaySite.staging.cloudAPI + path)!, token: "personal-cloud-token",
                                           method: "POST", body: body, timeout: 120).urlRequest()
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer personal-cloud-token")
        XCTAssertEqual(request.timeoutInterval, 120)
        XCTAssertEqual(body["timezone"] as? String, "Europe/Oslo")
        XCTAssertEqual(Set(body.keys), ["timezone", "messages", "agents"])
        XCTAssertEqual(RelayRequestRetry.automaticAttempts(method: "POST"), 1)
    }

    func testWorkspaceRosterFleetAndHistoricalSessionsAcrossMachines() throws {
        let roster = [RelayAgent(relay: ["name": "first", "address": "first@mac", "status": "online",
                                        "metadata": ["session_id": "mac-session", "cli": "codex"]]),
                      RelayAgent(relay: ["name": "human", "type": "human"]),
                      RelayAgent(relay: ["name": "old", "metadata": ["renamed_to": "first"]])]
        let fleet = [RelayAgent(fleet: ["name": "remote", "node": "linux", "session_id": "linux-session", "workerLiveness": "live"]),
                     RelayAgent(fleet: ["name": "first@mac", "node": "mac"])]
        let page = try SessionWorkGroupsPage.decode(Data("""
        {"contract":"session-intel-work-groups/1","workspace":"test","snapshotId":"one","asOf":"now","groups":[
          {"id":"project","summary":"Fleet project","memberCount":2,"decisions":[],"members":[
            {"session":{"source":"codex","sessionId":"linux-session"},"displayName":"Remote worker","lifecycle":"working","outcome":"unknown","humanDecision":"none","membershipEvidence":[]},
            {"session":{"source":"claude","sessionId":"historical-session"},"lifecycle":"ended","outcome":"unknown","humanDecision":"none","membershipEvidence":[]}
          ]}]
        }
        """.utf8))
        let context = OrchestratorChat.Context.assemble(roster: roster, fleet: fleet, groups: page.groups, source: { _ in "codex" })
        XCTAssertEqual(context.agents.map(\.name), ["first", "remote"])
        let body = try OrchestratorChat.body(turns: [.init(role: "user", content: "Find overlaps")], context: context)
        let agents = try XCTUnwrap(body["agents"] as? [JSONObject])
        XCTAssertEqual(agents.compactMap { $0["sessionId"] as? String }, ["mac-session", "linux-session"])
        XCTAssertNil(agents.first?["session_id"], "Cloud expects camelCase, not the bridge's snake_case")
        let projects = try XCTUnwrap(body["projects"] as? [JSONObject])
        let sessions = try XCTUnwrap(projects.first?["sessions"] as? [JSONObject])
        XCTAssertEqual(sessions.compactMap { $0["sessionId"] as? String }, ["linux-session", "historical-session"])
        XCTAssertEqual(sessions.first?["agentId"] as? String, "drive:linux/remote")
        XCTAssertNil(sessions.last?["agentId"], "Historical evidence must not invent a live recipient")
    }

    func testFleetUsesAllReportingMachinesAndExcludesOfflineNodes() {
        func node(_ name: String, status: String = "online", live: Bool = true) -> JSONObject {
            ["name": name, "status": status, "handlers_live": live,
             "capabilities": [["name": "relay:live-agents:v1", "metadata": ["names": [name + "-agent"]]]]]
        }
        let fleet = OrchestratorChat.fleet(nodes: [node("mac"), node("linux"), node("offline", status: "offline"),
                                                   node("stale", live: false)], roster: [])
        XCTAssertEqual(fleet.map(\.machine), ["mac", "linux"])
        XCTAssertEqual(fleet.map(\.name), ["mac-agent", "linux-agent"])
    }

    func testBoundedMultiTurnRequestKeepsNewestQuestionAndNamedAgent() throws {
        let agents = (0..<150).map { OrchestratorChat.Agent(id: "id-\($0)", name: "worker-\($0)", status: "online", sessionId: nil, source: nil) }
        let turns = (0..<60).map { OrchestratorChat.Turn(role: $0 % 2 == 0 ? "assistant" : "user", content: String(repeating: "\\\"😃", count: 4000)) }
            + [.init(role: "user", content: "Ask worker-149")]
        let body = try OrchestratorChat.body(turns: turns, context: .init(agents: agents, projects: []))
        let messages = try XCTUnwrap(body["messages"] as? [JSONObject])
        XCTAssertLessThanOrEqual(messages.count, 40)
        XCTAssertEqual(messages.last?["content"] as? String, "Ask worker-149")
        XCTAssertTrue(messages.allSatisfy { ($0["content"] as? String ?? "").utf16.count <= 12_000 })
        XCTAssertLessThanOrEqual(try JSONSerialization.data(withJSONObject: body).count, 120_000)
        let sent = try XCTUnwrap(body["agents"] as? [JSONObject])
        XCTAssertEqual(sent.count, 100)
        XCTAssertEqual(sent.first?["name"] as? String, "worker-149")
        XCTAssertThrowsError(try OrchestratorChat.body(turns: [.init(role: "user", content: String(repeating: "😃", count: 6001))], context: empty))
    }

    func testReplyParsingReferencesActionsAndMalformedAnswers() throws {
        let reply = try OrchestratorChat.decode(["message": "Two agents overlap.",
            "references": [["sessionId": "remote", "source": "codex", "title": "Remote work"]],
            "actions": [["id": "a1", "type": "send_message", "agentId": "worker", "message": "Coordinate first"]],
            "toolCalls": [["status": "completed"]]])
        XCTAssertEqual(reply.references.first?.sessionId, "remote")
        XCTAssertEqual(reply.actions.first?.agentId, "worker")
        XCTAssertTrue(try OrchestratorChat.decode(["message": "Answer"]).actions.isEmpty)
        for malformed: JSONObject in [[:], ["message": " "], ["message": 1], ["message": "Answer", "references": [[:]]]] {
            XCTAssertThrowsError(try OrchestratorChat.decode(malformed))
        }
    }

    func testErrorStatesExplainAuthorizationServerAndConnectionFailures() {
        XCTAssertTrue(OrchestratorChat.errorMessage(RelayAPIError(message: "denied", status: 403)).contains("Sign in again"))
        XCTAssertTrue(OrchestratorChat.errorMessage(RelayAPIError(message: "missing", status: 404)).contains("this server"))
        XCTAssertTrue(OrchestratorChat.errorMessage(RelayAPIError(message: "no key", status: 503)).contains("unavailable"))
        XCTAssertTrue(OrchestratorChat.errorMessage(URLError(.notConnectedToInternet)).contains("connection"))
    }
}

@MainActor final class OrchestratorConversationTests: XCTestCase {
    private func finished(_ model: OrchestratorConversation) async throws {
        for _ in 0..<1000 {
            if !model.sending { return }
            await Task.yield()
        }
        XCTFail("Inference did not complete")
    }
    func testMultiTurnAndExplicitRetryDoNotDuplicateFailedQuestion() async throws {
        let model = OrchestratorConversation()
        model.send("First") { turns in
            XCTAssertEqual(turns.map(\.role), ["user"])
            return (.init(message: "Answer"), "Workspace context")
        }
        XCTAssertTrue(model.sending)
        try await finished(model)
        XCTAssertFalse(model.sending)
        model.send("Second") { turns in
            XCTAssertEqual(turns.map(\.content), ["First", "Answer", "Second"])
            throw RelayAPIError(message: "unavailable", status: 503)
        }
        try await finished(model)
        XCTAssertNotNil(model.error)
        XCTAssertEqual(model.turns.count, 3)
        model.send("Second") { turns in
            XCTAssertEqual(turns.map(\.content), ["First", "Answer", "Second"])
            return (.init(message: "Follow-up"), nil)
        }
        try await finished(model)
        XCTAssertEqual(model.turns.map(\.role), ["user", "assistant", "user", "assistant"])
        XCTAssertNil(model.error)
    }
    func testClearCancelsPendingAnswerAndRejectsItAfterNewConversation() async throws {
        let model = OrchestratorConversation()
        var gate: CheckedContinuation<Void, Never>?
        model.send("Old workspace") { _ in
            await withCheckedContinuation { gate = $0 }
            return (.init(message: "Stale"), nil)
        }
        while gate == nil { await Task.yield() }
        model.send("Duplicate") { _ in XCTFail("Concurrent request"); return (.init(message: "Wrong"), nil) }
        XCTAssertEqual(model.turns.count, 1)
        model.reset()
        model.send("New workspace") { _ in (.init(message: "Current"), nil) }
        try await finished(model)
        gate?.resume()
        for _ in 0..<10 { await Task.yield() }
        XCTAssertEqual(model.turns.map(\.content), ["New workspace", "Current"])
    }
    func testEmptyAndOverlongQuestionsNeverRunInference() {
        let model = OrchestratorConversation()
        let infer: ([OrchestratorChat.Turn]) async throws -> (OrchestratorChat.Reply, String?) = { _ in
            XCTFail("Must not infer"); return (.init(message: "wrong"), nil)
        }
        model.send(" \n ", infer: infer)
        XCTAssertTrue(model.turns.isEmpty)
        model.send(String(repeating: "a", count: 12_001), infer: infer)
        XCTAssertTrue(model.turns.isEmpty)
        XCTAssertNotNil(model.error)
    }
}
