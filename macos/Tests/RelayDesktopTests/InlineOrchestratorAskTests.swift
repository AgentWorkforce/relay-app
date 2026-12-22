import RelayDesktopCore
import XCTest
@testable import RelayDesktop

/// Asking the Orchestrator from a session answers there: the page stays put,
/// nothing joins the Orchestrator's conversation until the person continues.
@MainActor final class InlineOrchestratorAskTests: XCTestCase {
    func testAnInlineAnswerStaysOnThePageUntilCarriedIntoTheOrchestrator() async throws {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in
            ["enabled": true, "enabled_by_environment": false, "available": true,
             "backend": "local_provider", "provider": "claude"] as [String: Any]
        }
        let asked = Locked<[String: Any]?>(nil)
        core.on("skip_panel.ask") { params in
            asked.value = params
            return ["message": "The test now waits for the reconnect event. 20 of 20 runs pass.",
                    "suggestions": [], "actions": []] as [String: Any]
        }
        let suite = "inline-ask-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), manageSystemServices: false, defaults: defaults)
        let panel = model.skipPanel
        let running = Task { await panel.run(identity: model.readIdentity) }
        defer { running.cancel() }
        let enabled = await eventually { panel.isEnabled }
        XCTAssertTrue(enabled)
        model.page = .sessions

        let answer = try await panel.answerInline("Summarise this session", title: "Fix flaky upload tests",
                                                  context: "Session: Fix flaky upload tests")
        XCTAssertEqual(answer.message, "The test now waits for the reconnect event. 20 of 20 runs pass.")
        let page = try XCTUnwrap(asked.value?["page"] as? [String: Any])
        XCTAssertEqual(page["title"] as? String, "Fix flaky upload tests")
        XCTAssertEqual(page["text"] as? String, "Session: Fix flaky upload tests")
        XCTAssertEqual(asked.value?["question"] as? String, "Summarise this session")
        // Answering in place neither moves the window nor adds to the
        // Orchestrator's own conversation.
        XCTAssertEqual(model.page, .sessions)
        XCTAssertNil(panel.threads["local-assistant"])

        let scope = OrchestratorScope(kind: "Session", title: "Fix flaky upload tests", reference: "session:s1")
        panel.carryInline("Summarise this session", scope: scope, answer: answer.message, owner: "someone-else")
        XCTAssertNil(panel.threads["local-assistant"], "Only the person who asked can carry the answer")
        panel.carryInline("Summarise this session", scope: scope, answer: answer.message, owner: model.readIdentity)
        let turns = try XCTUnwrap(panel.threads["local-assistant"]?.turns)
        XCTAssertEqual(turns.map(\.role), ["user", "assistant"])
        XCTAssertEqual(OrchestratorDraft.parse(turns[0].content).text, "Summarise this session")
        XCTAssertEqual(OrchestratorDraft.parse(turns[0].content).scopes, [scope])
        XCTAssertEqual(turns[1].content, answer.message)
    }

    func testAnInlineQuestionIsRefusedWhileTheOrchestratorIsOff() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in
            ["enabled": false, "enabled_by_environment": false, "available": true,
             "backend": "local_provider", "provider": "claude"] as [String: Any]
        }
        let suite = "inline-ask-off-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), manageSystemServices: false, defaults: defaults)
        do {
            _ = try await model.skipPanel.answerInline("Summarise this session", title: "t", context: "c")
            XCTFail("An answer while the Orchestrator is off")
        } catch {
            XCTAssertEqual(error.localizedDescription, SkipPanelCopy.inlineOff)
        }
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
    }
}
