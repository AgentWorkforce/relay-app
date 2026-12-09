import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class LocalAssistantTests: XCTestCase {
    private let page = SkipPageSnapshot(key: "local-assistant", title: "Skip", text: "Fix login · codex:one")
    private let available: [String: Any] = ["enabled": true, "enabled_by_environment": false,
        "available": true, "backend": "local_provider", "provider": "codex"]

    func testOnlyVerifiedLocalProviderExposesTheAssistant() throws {
        let old = try JSONDecoder().decode(SkipPanelState.self, from: Data(#"{"enabled":true,"enabled_by_environment":false}"#.utf8))
        XCTAssertFalse(old.localAssistantAvailable)
        XCTAssertFalse(SkipPanelState(available: true, backend: "cloud", enabled: true, enabledByEnvironment: false, provider: "codex").localAssistantAvailable)
        XCTAssertFalse(SkipPanelState(available: true, backend: "local_provider", enabled: true, enabledByEnvironment: false, provider: "unknown").localAssistantAvailable)
        for provider in ["claude", "codex"] {
            XCTAssertTrue(SkipPanelState(available: true, backend: "local_provider", enabled: true, enabledByEnvironment: false, provider: provider).localAssistantAvailable)
        }
    }

    func testLocalQuestionUsesAskAndNeverWorkspaceSkipMessages() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in ["message": "Two sessions need you.", "suggestions": [], "actions": []] }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "What needs me?"
        model.scopes = [OrchestratorScope(kind: "Session", title: "Fix login", reference: "codex:one")]
        await model.sendLocal()
        XCTAssertEqual(model.thread?.turns.last?.content, "Two sessions need you.")
        XCTAssertEqual(model.draft, "")
        let question = core.lastParams("skip_panel.ask")?["question"] as? String ?? ""
        let context = (core.lastParams("skip_panel.ask")?["page"] as? [String: Any])?["text"] as? String
        XCTAssertEqual(context, "Session: Fix login\nReference: codex:one\nOnly the reference is available; no transcript has been read.")
        XCTAssertTrue(question.hasSuffix("What needs me?"))
        XCTAssertEqual(core.callCount("messages.send"), 0)
        XCTAssertEqual(core.callCount("messages.history"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_start"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), 0)
    }

    func testFailureRestoresDraftAndScopesWithoutRetry() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in throw FakeCore.Failure(kind: "refused", message: "Sign in to Codex.") }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "Why?"
        model.scopes = [OrchestratorScope(kind: "Session", title: "Fix login", reference: "codex:one")]
        await model.sendLocal()
        XCTAssertEqual(model.draft, "Why?")
        XCTAssertEqual(model.scopes.count, 1)
        XCTAssertEqual(model.thread?.error, "Sign in to Codex.")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1)
        XCTAssertEqual(core.callCount("messages.send"), 0)
        model.connectionChanged()
        XCTAssertFalse(model.isEnabled, "reconnected cores must prove local availability again")
    }

    func testLegacyCoreCannotSendOrAsk() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.state != nil }
        model.show(page)
        model.draft = "Who is stuck?"
        XCTAssertFalse(model.isAvailable)
        XCTAssertFalse(model.canSendLocal)
        await model.sendLocal()
        await model.ask("Who is stuck?")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertEqual(core.callCount("messages.send"), 0)
    }
    func testLateLocalAnswerNeverCrossesAnOwnerSwitch() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in
            release.wait()
            return ["message": "Old private answer", "suggestions": [], "actions": []]
        }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        var running = Task { await model.run(identity: "me|workspace") }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "Old private question"
        let sending = Task { await model.sendLocal() }
        _ = await eventually { core.callCount("skip_panel.ask") == 1 }
        running.cancel()
        running = Task { await model.run(identity: "someone-else|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled && model.thread == nil && model.draft.isEmpty }
        model.draft = "New draft"
        release.signal()
        await sending.value
        XCTAssertNil(model.thread)
        XCTAssertEqual(model.draft, "New draft")
        XCTAssertEqual(core.callCount("messages.send"), 0)
    }

}
