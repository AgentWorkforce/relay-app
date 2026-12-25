import Foundation
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

private func speechPanelState(_ provider: String, enabled: Bool = true, environment: Bool = false) -> [String: Any] {
    ["enabled": enabled, "available": true, "backend": "local_provider", "provider": provider,
     "enabled_by_environment": environment]
}

/// Observed provider/state changes retire old speech without permission,
/// provider or hosted-service calls. Everything crosses FakeCore sockets.
@MainActor
final class LocalSpeechTransitionTests: XCTestCase {
    private func panel(_ core: FakeCore, speech: FakeLocalSpeech) -> SkipPanelModel {
        let client = CoreClient(socketPath: core.path)
        return SkipPanelModel(client: client,
            conversation: LocalConversationServices(capability: { try await client.skipPanelVoiceState() },
                nativeUnavailable: { nil }, driver: { speech }),
            dictation: LocalDictationServices(unavailable: { nil }, driver: { speech }))
    }

    private func noHostedCalls(_ core: FakeCore) {
        for method in ["skip_panel.voice_start", "skip_panel.voice_usage", "messages.send"] {
            XCTAssertEqual(core.callCount(method), 0, method)
        }
    }

    func testUsableProviderSwitchClosesOldTurnAndPreservesChosenVisibleEvidence() async throws {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in speechPanelState("claude") }
        core.on("skip_panel.voice_state") { _ in ["available": false, "mode": "local_turns"] }
        core.on("skip_panel.ask_stream") { _ in ["id": "old-provider-question"] }
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_read") { _ in
            release.wait()
            return ["seq": 1, "text": "Old provider answer", "answer": ["message": "Old provider answer", "suggestions": [], "actions": []]]
        }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        let rows = LocalSessionRow.merge(uploads: [UploadSession(included: false, isAgent: false,
            sessionId: "visible", source: "codex", status: .notShared, title: "Visible")], sessions: [])
        model.readSessionRows = { $0 == "owner|workspace" ? rows : [] }
        model.show(model.visiblePage(owner: "owner|workspace"))
        model.draft = "Keep this typed draft"
        model.scopes = [OrchestratorScope(kind: "Session", title: "Visible", reference: "codex:visible")]
        let token = model.contextSelectionToken
        XCTAssertTrue(model.captureContext(reference: "codex:visible", text: "Chosen visible facts", token: token, owner: "owner|workspace"))
        await model.startLocalConversation(owner: "owner|workspace", current: { true }, taskTopics: { nil })
        let staleSpeech = speech.receive
        speech.receive?(.utterance("Explain the chosen session"))
        let asked = await eventually { core.callCount("skip_panel.ask_read") == 1 }
        XCTAssertTrue(asked)
        let connection = try XCTUnwrap(core.connectionIDs("skip_panel.ask_stream").last)
        let reads = core.callCount("skip_panel.voice_state")
        core.on("skip_panel.state") { _ in speechPanelState("codex") }
        await model.refreshState()
        XCTAssertTrue(model.isEnabled)
        XCTAssertEqual(model.providerName, "Codex")
        XCTAssertFalse(model.contextSelectionToken == token)
        XCTAssertFalse(model.conversation.isOnCall)
        XCTAssertFalse(model.dictation.isOn)
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), reads + 1)
        XCTAssertEqual(model.visibleSessions(owner: "owner|workspace").map(\.id), ["codex:visible"])
        XCTAssertTrue(model.visibleSessions(owner: "other-owner").isEmpty)
        XCTAssertEqual(model.draft, "Keep this typed draft")
        XCTAssertEqual(model.scopes.map(\.reference), ["codex:visible"])
        XCTAssertFalse(model.captureContext(reference: "retired", text: "Late facts", token: token))
        staleSpeech?(.utterance("Retired callback"))
        release.signal()
        let closed = await eventually { core.connectionClosed(connection) }
        XCTAssertTrue(closed)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 1)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertTrue(speech.said.isEmpty)
        XCTAssertGreaterThan(speech.listeningStops, 0)
        XCTAssertGreaterThan(speech.speakingStops, 0)
        XCTAssertFalse(model.thread?.turns.contains(where: { $0.content == "Old provider answer" }) == true)
        XCTAssertTrue(model.thread?.turns.contains(where: { $0.content.contains("Explain the chosen session") }) == true)
        noHostedCalls(core)
    }

    func testUsableProviderSwitchRejectsRetiredDictation() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in speechPanelState("claude") }
        core.on("skip_panel.voice_state") { _ in ["available": false, "mode": "local_turns"] }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.draft = "Keep typed text"
        await model.startLocalDictation(owner: "owner|workspace", current: { true })
        let retired = speech.receive
        let token = model.contextSelectionToken
        core.on("skip_panel.state") { _ in speechPanelState("codex") }
        await model.refreshState()
        XCTAssertFalse(model.contextSelectionToken == token)
        XCTAssertFalse(model.dictation.isOn)
        retired?(.utterance("Old provider's final words"))
        XCTAssertEqual(model.draft, "Keep typed text")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 0)
        noHostedCalls(core)
    }

    func testStateChangesRecheckCapabilityAndOldIdleReplyCannotReenableConversation() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in speechPanelState("codex") }
        let lock = NSLock()
        var reads = 0
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.voice_state") { _ in
            let read = lock.withLock { reads += 1; return reads }
            if read == 1 {
                release.wait()
                return ["available": false, "mode": "local_turns"]
            }
            return ["available": false, "reason": "New capability is unavailable"]
        }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        let first = Task { await model.refreshState() }
        let waiting = await eventually { core.callCount("skip_panel.voice_state") == 1 }
        XCTAssertTrue(waiting)
        let token = model.contextSelectionToken
        core.on("skip_panel.state") { _ in speechPanelState("codex", environment: true) }
        await model.refreshState()
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), 2, "State qualification does not wait for Home's timer")
        XCTAssertEqual(model.contextSelectionToken, token, "The same usable provider needs no turn invalidation")
        XCTAssertFalse(model.conversation.canStart)
        release.signal()
        await first.value
        XCTAssertFalse(model.conversation.canStart, "A stale positive idle response cannot replace a newer refusal")
        XCTAssertEqual(model.conversation.unavailable, "New capability is unavailable")
        await model.refreshState()
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), 2, "An unchanged state adds no capability read")
        core.on("skip_panel.state") { _ in speechPanelState("codex", enabled: false) }
        await model.refreshState()
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), 3, "A disabled state is requalified too")
        XCTAssertFalse(model.conversation.canStart)
        XCTAssertEqual(speech.authorizations, 0)
        XCTAssertEqual(speech.listens, 0)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 0)
        noHostedCalls(core)
    }

    func testEarlierSettingCapabilityReadCannotClearTheNextPendingWrite() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in speechPanelState("claude") }
        let capabilityGate = DispatchSemaphore(value: 0)
        let writeGate = DispatchSemaphore(value: 0)
        defer { capabilityGate.signal(); writeGate.signal() }
        let lock = NSLock()
        var reads = 0
        core.on("skip_panel.voice_state") { _ in
            let read = lock.withLock { reads += 1; return reads }
            if read == 2 { capabilityGate.wait() }
            if read < 3 { return ["available": false, "mode": "local_turns"] }
            return ["available": false]
        }
        core.on("skip_panel.set_enabled") { params in
            if params["enabled"] as? Bool == false {
                writeGate.wait()
                return speechPanelState("codex", enabled: false)
            }
            return speechPanelState("codex")
        }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        let ready = await eventually { model.isEnabled && core.callCount("skip_panel.voice_state") == 1 }
        XCTAssertTrue(ready)
        let first = Task { await model.setEnabled(true) }
        let checking = await eventually { core.callCount("skip_panel.voice_state") == 2 }
        XCTAssertTrue(checking)
        XCTAssertFalse(model.isSettingPending)
        let second = Task { await model.setEnabled(false) }
        let pending = await eventually { core.callCount("skip_panel.set_enabled") == 2 }
        XCTAssertTrue(pending)
        XCTAssertTrue(model.isSettingPending)
        capabilityGate.signal()
        await first.value
        XCTAssertTrue(model.isSettingPending, "A retired setter's defer cannot clear a newer write")
        writeGate.signal()
        await second.value
        XCTAssertFalse(model.isSettingPending)
        XCTAssertFalse(model.isEnabled)
        XCTAssertFalse(model.conversation.canStart)
        XCTAssertEqual(speech.authorizations, 0)
        noHostedCalls(core)
    }
}
