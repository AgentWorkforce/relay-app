import Speech
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class LocalSpeechIntegrationTests: XCTestCase {
    private func panel(_ core: FakeCore, speech: FakeLocalSpeech) -> SkipPanelModel {
        core.on("skip_panel.state") { _ in ["enabled":true,"available":true,"backend":"local_provider","provider":"codex","enabled_by_environment":false] }
        let client = CoreClient(socketPath: core.path)
        return SkipPanelModel(client: client,
            conversation: LocalConversationServices(capability: { try await client.skipPanelVoiceState() }, nativeUnavailable: { nil }, driver: { speech }),
            dictation: LocalDictationServices(unavailable: { nil }, driver: { speech }))
    }

    func testSpokenTurnUsesOwnedLocalStreamAndEndClosesItsSocket() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        core.on("skip_panel.voice_state") { _ in ["available":false,"mode":"local_turns"] }
        core.on("skip_panel.ask_stream") { _ in ["id":"spoken-question"] }
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_read") { _ in
            release.wait()
            return ["seq":1,"text":"Late answer","answer":["message":"Late answer","suggestions":[],"actions":[]]]
        }
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "Only the visible page"))
        model.draft = "Typed draft stays here"
        model.scopes = [OrchestratorScope(kind: "Session", title: "Visible session", reference: "codex:visible")]
        model.captureContext(reference: "codex:visible", text: "Visible chosen facts")
        await model.startLocalConversation(owner: "owner|workspace", current: { true }, taskTopics: { nil })
        speech.receive?(.utterance("Explain this session"))
        let asked = await eventually { core.callCount("skip_panel.ask_read") == 1 }
        XCTAssertTrue(asked)
        let params = core.lastParams("skip_panel.ask_stream") ?? [:]
        XCTAssertEqual(params["spoken"] as? Bool, true)
        XCTAssertTrue(((params["page"] as? [String: Any])?["text"] as? String ?? "").contains("Visible chosen facts"))
        let connection = try XCTUnwrap(core.connectionIDs("skip_panel.ask_stream").last)
        model.conversation.end()
        release.signal()
        let closed = await eventually { core.connectionClosed(connection) }
        XCTAssertTrue(closed)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 1)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertEqual(core.callCount("skip_panel.ask_cancel"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_start"), 0)
        XCTAssertEqual(core.callCount("skip_panel.voice_usage"), 0)
        XCTAssertEqual(core.callCount("messages.send"), 0)
        XCTAssertEqual(model.draft, "Typed draft stays here")
        XCTAssertTrue(model.thread?.turns.contains(where: { $0.role == "user" && $0.content.contains("Explain this session") }) == true)
        XCTAssertFalse(model.thread?.turns.contains(where: { $0.content == "Late answer" }) == true)
        XCTAssertTrue(speech.said.isEmpty)
    }

    func testSpokenTurnRechecksHiddenSessionsAfterConversationStarts() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        core.on("skip_panel.voice_state") { _ in ["available":false,"mode":"local_turns"] }
        core.on("skip_panel.ask_stream") { _ in ["id":"hidden-spoken-question"] }
        core.on("skip_panel.ask_read") { _ in ["seq":1,"text":"Done","answer":["message":"Done","suggestions":[],"actions":[]]] }
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        let rows = LocalSessionRow.merge(uploads: [UploadSession(included: false, isAgent: false, sessionId: "hidden-later", source: "codex", status: .notShared, title: "Private hidden title")], sessions: [])
        model.readSessionRows = { $0 == "owner|workspace" ? rows : [] }
        model.show(model.visiblePage(owner: "owner|workspace"))
        XCTAssertTrue(model.captureContext(reference: "session:codex:hidden-later", text: "Private captured transcript", sessionIDs: ["codex:hidden-later"]))
        model.scopes = [OrchestratorScope(kind: "Session", title: "Private hidden title", reference: "session:codex:hidden-later")]
        var hidden: Set<String> = []
        await model.startLocalConversation(owner: "owner|workspace", current: { true }, taskTopics: { nil }, hidden: { hidden })
        hidden = ["codex:hidden-later"]
        speech.receive?(.utterance("What now?"))
        let answered = await eventually { speech.said == ["Done"] }
        XCTAssertTrue(answered)
        let asked = String(describing: core.lastParams("skip_panel.ask_stream"))
        XCTAssertFalse(asked.contains("Private captured transcript"))
        XCTAssertFalse(asked.contains("Private hidden title"))
        XCTAssertFalse(asked.contains("hidden-later"))
        XCTAssertTrue(asked.contains("What now?"))
        model.conversation.end()
    }

    func testDictationNeedsNoConversationModeAndNeverCallsAnyModelOrVoiceRPC() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        let qualified = await eventually { core.callCount("skip_panel.voice_state") == 1 }
        XCTAssertTrue(qualified)
        let capabilityReads = core.callCount("skip_panel.voice_state")
        model.draft = "Existing"
        await model.startLocalDictation(owner: "owner|workspace", current: { true })
        speech.receive?(.utterance("new words"))
        XCTAssertEqual(model.draft, "Existing new words")
        XCTAssertEqual(core.callCount("skip_panel.voice_state"), capabilityReads, "Dictation adds no capability or inference request")
        for method in ["skip_panel.ask", "skip_panel.ask_stream", "skip_panel.voice_start", "skip_panel.voice_usage", "messages.send"] {
            XCTAssertEqual(core.callCount(method), 0, method)
        }
    }

    func testNoThirdPartySpeechVoiceIsSelected() {
        XCTAssertTrue(NativeLocalSpeech.isInstalledAppleVoice("com.apple.voice.compact.en-US.Samantha"))
        XCTAssertFalse(NativeLocalSpeech.isInstalledAppleVoice("com.example.online.voice"))
        XCTAssertFalse(NativeLocalSpeech.isInstalledAppleVoice(""))
    }

    func testRetiredDictationNeverAppendsToTheNextOwnerDraft() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        var running = Task { await model.run(identity: "owner|workspace") }
        _ = await eventually { model.isEnabled }
        await model.startLocalDictation(owner: "owner|workspace", current: { true })
        let stale = speech.receive
        let token = model.contextSelectionToken
        running.cancel()
        running = Task { await model.run(identity: "next-owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled && model.contextSelectionToken != token }
        model.draft = "New owner draft"
        stale?(.utterance("Old private words"))
        XCTAssertEqual(model.draft, "New owner draft")
        XCTAssertFalse(model.dictation.isOn)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 0)
    }

    func testRecognitionRequestsRequireOnDeviceProcessing() {
        let request = NativeLocalSpeech.recognitionRequest()
        XCTAssertTrue(request.requiresOnDeviceRecognition)
        XCTAssertTrue(request.shouldReportPartialResults)
    }

    func testProviderLossEndsSpeechAndHidesTheAssistantWithoutFallback() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        core.on("skip_panel.voice_state") { _ in ["available":false,"mode":"local_turns"] }
        core.on("skip_panel.ask") { _ in
            core.on("skip_panel.state") { _ in ["enabled":false,"available":false,"backend":"local_provider","enabled_by_environment":false] }
            throw FakeCore.Failure(kind: "refused", message: "Sign in to Codex.")
        }
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "Visible facts"))
        await model.startLocalConversation(owner: "owner|workspace", current: { true }, taskTopics: { nil })
        speech.receive?(.utterance("Question"))
        let ended = await eventually { !model.isEnabled && !model.conversation.isOnCall }
        XCTAssertTrue(ended)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1)
        XCTAssertEqual(core.callCount("skip_panel.voice_start"), 0)
        XCTAssertEqual(core.callCount("messages.send"), 0)
        XCTAssertTrue(speech.said.isEmpty)
    }

    func testVoiceSelectionHonorsTheDefaultLocaleAndRejectsNoveltyOrOtherRegions() {
        let voices = [
            NativeLocalSpeech.VoiceCandidate(identifier: "com.apple.voice.novelty", language: "en-US", novelty: true),
            NativeLocalSpeech.VoiceCandidate(identifier: "com.apple.voice.personal", language: "en-US", novelty: false, personal: true),
            NativeLocalSpeech.VoiceCandidate(identifier: "com.apple.voice.british", language: "en-GB", novelty: false),
            NativeLocalSpeech.VoiceCandidate(identifier: "com.apple.voice.standard", language: "en-US", novelty: false),
            NativeLocalSpeech.VoiceCandidate(identifier: "com.apple.voice.preferred", language: "en-US", novelty: false),
            NativeLocalSpeech.VoiceCandidate(identifier: "com.example.online", language: "en-US", novelty: false),
        ]
        let choose = { (preferred: String?, locale: String) in
            NativeLocalSpeech.voiceIdentifier(in: voices, defaultIdentifier: preferred, locale: locale)
        }
        XCTAssertEqual(choose("com.apple.voice.preferred", "en_US"), "com.apple.voice.preferred")
        XCTAssertEqual(choose("com.apple.voice.british", "en_US"), "com.apple.voice.standard")
        XCTAssertEqual(choose(nil, "en_GB"), "com.apple.voice.british")
        XCTAssertEqual(choose("com.example.online", "en_US_POSIX"), "com.apple.voice.standard")
        XCTAssertNil(choose(nil, "en_AU"))
        XCTAssertNil(choose(nil, "de_DE"))
        for excluded in voices.prefix(2) {
            XCTAssertNil(NativeLocalSpeech.voiceIdentifier(in: [excluded], defaultIdentifier: excluded.identifier, locale: "en_US"))
        }
    }

    func testPendingTypedAnswerDisablesAndExplainsTheConversationControl() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        core.on("skip_panel.voice_state") { _ in ["available":false,"mode":"local_turns"] }
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask") { _ in
            release.wait()
            return ["message":"Typed answer","suggestions":[],"actions":[]]
        }
        let running = Task { await model.run(identity: "owner|workspace") }
        defer { running.cancel() }
        let ready = await eventually { model.canStartLocalConversation }
        XCTAssertTrue(ready)
        model.show(SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "Visible facts"))
        model.draft = "Typed question"
        let pending = Task { await model.sendLocal() }
        let asked = await eventually { core.callCount("skip_panel.ask") == 1 }
        XCTAssertTrue(asked)
        XCTAssertFalse(model.canStartLocalConversation)
        XCTAssertEqual(model.localConversationHelp, "Wait for the current answer before starting a conversation.")
        await model.startLocalConversation(owner: "owner|workspace", current: { true }, taskTopics: { nil })
        XCTAssertEqual(speech.authorizations, 0)
        release.signal()
        await pending.value
        XCTAssertTrue(model.canStartLocalConversation)
    }


    func testOwnerChangesClearRetainedDictationAndConversationFeedback() async {
        let core = FakeCore()
        defer { core.stop() }
        let speech = FakeLocalSpeech()
        let model = panel(core, speech: speech)
        core.on("skip_panel.voice_state") { _ in ["available":false,"mode":"local_turns"] }
        var running = Task { await model.run(identity: "first|workspace") }
        _ = await eventually { model.isEnabled }
        await model.startLocalDictation(owner: "first|workspace", current: { true })
        speech.receive?(.partial("First owner's private words"))
        XCTAssertFalse(model.dictation.heard.isEmpty)
        XCTAssertTrue(model.speechFeedbackIsCurrent(owner: "first|workspace"))
        XCTAssertFalse(model.speechFeedbackIsCurrent(owner: "second|workspace"), "Rendering the next owner cannot expose old words before run retires them")
        let first = model.contextSelectionToken
        running.cancel()
        running = Task { await model.run(identity: "second|workspace") }
        _ = await eventually { model.isEnabled && model.contextSelectionToken != first }
        XCTAssertTrue(model.dictation.heard.isEmpty)
        XCTAssertNil(model.dictation.error)
        await model.startLocalConversation(owner: "second|workspace", current: { true }, taskTopics: { nil })
        speech.receive?(.partial("Second owner's private words"))
        speech.receive?(.failed("Second owner's private error"))
        XCTAssertNotNil(model.conversation.error)
        let second = model.contextSelectionToken
        running.cancel()
        running = Task { await model.run(identity: "third|workspace") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled && model.contextSelectionToken != second }
        XCTAssertTrue(model.conversation.heard.isEmpty)
        XCTAssertTrue(model.conversation.partial.isEmpty)
        XCTAssertNil(model.conversation.error)
        XCTAssertTrue(model.dictation.heard.isEmpty)
        XCTAssertNil(model.dictation.error)
    }

}
