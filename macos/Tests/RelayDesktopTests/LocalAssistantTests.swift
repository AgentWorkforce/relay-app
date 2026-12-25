import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class LocalAssistantTests: XCTestCase {
    private let page = SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "Fix login · codex:one")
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
        XCTAssertTrue(context?.contains("Session: Fix login\nReference: codex:one\nOnly the reference is available; no transcript has been read.") == true)
        XCTAssertTrue(context?.contains("Session index and workspace history could not be read.") == true)
        XCTAssertTrue(question.hasSuffix("What needs me?"))
        XCTAssertEqual(core.callCount("messages.send"), 0)
        XCTAssertEqual(core.callCount("messages.history"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_start"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_usage"), 0)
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

    func testContextChoicesBelongToTheOwnerAndConnectionThatDisplayedThem() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        var running = Task { await model.run(identity: "me|workspace") }
        _ = await eventually { model.isEnabled }
        let beforeReconnect = model.contextSelectionToken
        let rows = LocalSessionRow.merge(uploads: [UploadSession(included: false, isAgent: false, sessionId: "visible", source: "codex", status: .notShared, title: "Visible")], sessions: [])
        model.readSessionRows = { $0 == "me|workspace" ? rows : [] }
        XCTAssertEqual(model.visibleSessions(owner: "me|workspace").map(\.id), ["codex:visible"])
        XCTAssertTrue(model.visibleSessions(owner: "another-owner").isEmpty)
        XCTAssertTrue(model.captureContext(reference: "current", text: "Current facts", token: beforeReconnect))
        XCTAssertFalse(model.captureContext(reference: "wrong-owner", text: "Wrong facts", token: beforeReconnect, owner: "another-owner"))
        XCTAssertTrue(model.captureContext(reference: "qualified-owner", text: "Current facts", token: beforeReconnect, owner: "me|workspace"))
        model.connectionChanged()
        await model.refreshState()
        XCTAssertTrue(model.isEnabled)
        XCTAssertEqual(model.visibleSessions(owner: "me|workspace").map(\.id), ["codex:visible"], "The active owner can read the current source after reconnecting")
        XCTAssertFalse(model.captureContext(reference: "old-connection", text: "Old facts", token: beforeReconnect))
        let beforeOwnerSwitch = model.contextSelectionToken
        running.cancel()
        running = Task { await model.run(identity: "someone-else|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled && model.contextSelectionToken != beforeOwnerSwitch }
        XCTAssertFalse(model.captureContext(reference: "old-owner", text: "Old private facts", token: beforeOwnerSwitch))
        XCTAssertTrue(model.captureContext(reference: "new-owner", text: "New facts", token: model.contextSelectionToken))
    }

    func testDefaultQuestionUsesLoadedRowsAndExcludesHiddenRows() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in ["message":"Done", "suggestions":[], "actions":[]] }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        let rows = LocalSessionRow.merge(uploads: ["visible", "hidden"].map { UploadSession(included: false, isAgent: false, sessionId: $0, source: "codex", status: .notShared, title: $0) }, sessions: [])
        model.readSessionRows = { $0 == "me|workspace" ? rows : [] }
        model.show(.home)
        model.draft = "What needs me?"
        await model.sendLocal(hidden: ["codex:hidden"])
        let context = (core.lastParams("skip_panel.ask")?["page"] as? [String: Any])?["text"] as? String ?? ""
        XCTAssertTrue(context.contains("codex:visible"))
        XCTAssertFalse(context.contains("codex:hidden"))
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

    func testTransientStateFailureKeepsTheOwnedAnswerUntilExplicitUnavailable() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in release.wait(); return ["message": "Answer", "suggestions": [], "actions": []] }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "Keep this answer"
        let sending = Task { await model.sendLocal() }
        _ = await eventually { core.callCount("skip_panel.ask") == 1 }
        let token = model.contextSelectionToken
        core.on("skip_panel.state") { _ in throw FakeCore.Failure(kind: "cloud_failed", message: "Transient status timeout") }
        await model.refreshState()
        XCTAssertTrue(model.isEnabled)
        XCTAssertTrue(model.isAsking)
        XCTAssertEqual(model.contextSelectionToken, token)
        XCTAssertEqual(model.draft, "")
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false, "available": false] }
        await model.refreshState()
        XCTAssertFalse(model.isEnabled)
        XCTAssertFalse(model.isAsking)
        XCTAssertEqual(model.draft, "Keep this answer")
        release.signal()
        await sending.value
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1)
        XCTAssertEqual(core.callCount("messages.send"), 0)
    }

    func testReconnectRestoresHomeDraftAndScopesWithoutEnteringThePageComposer() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in
            release.wait()
            return ["message": "Late answer", "suggestions": [], "actions": []]
        }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "Keep this local question"
        let scope = OrchestratorScope(kind: "Session", title: "Visible session", reference: "codex:one")
        model.scopes = [scope]
        let sending = Task { await model.sendLocal() }
        let asked = await eventually { core.callCount("skip_panel.ask") == 1 }
        XCTAssertTrue(asked)
        model.connectionChanged()
        XCTAssertEqual(model.draft, "Keep this local question")
        XCTAssertEqual(model.scopes, [scope])
        XCTAssertEqual(model.pageDraft, "", "Home never restores into the page composer")
        XCTAssertFalse(model.isAsking)
        release.signal()
        await sending.value
        XCTAssertTrue(model.thread?.turns.isEmpty == true)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1, "Reconnect never retries the question")
        XCTAssertEqual(core.callCount("messages.send"), 0)
    }

    func testHidingCapturedSessionDropsItsEvidenceBeforeSend() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in ["message": "Done", "suggestions": [], "actions": []] }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        let rows = LocalSessionRow.merge(uploads: [UploadSession(included: false, isAgent: false, sessionId: "hidden-later", source: "codex", status: .notShared, title: "Private hidden title")], sessions: [])
        model.readSessionRows = { $0 == "me|workspace" ? rows : [] }
        model.show(model.visiblePage(owner: "me|workspace"))
        XCTAssertTrue(model.captureContext(reference: "session:codex:hidden-later", text: "Private captured transcript", sessionIDs: ["codex:hidden-later"]))
        model.scopes = [OrchestratorScope(kind: "Session", title: "Private hidden title", reference: "session:codex:hidden-later")]
        model.draft = "What now?"
        await model.sendLocal(hidden: ["codex:hidden-later"])
        let asked = String(describing: core.lastParams("skip_panel.ask"))
        XCTAssertFalse(asked.contains("Private captured transcript"))
        XCTAssertFalse(asked.contains("Private hidden title"))
        XCTAssertFalse(asked.contains("hidden-later"))
        XCTAssertTrue(asked.contains("What now?"))
    }

}
