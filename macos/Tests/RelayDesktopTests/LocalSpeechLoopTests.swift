import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class FakeLocalSpeech: LocalSpeechDriver {
    var permitted = true
    var authorizeGate: (() async -> Void)?
    var authorizations = 0
    var listens = 0
    var listeningStops = 0
    var speakingStops = 0
    var said: [String] = []
    var receive: (@MainActor (LocalSpeechEvent) -> Void)?
    var finished: (@MainActor () -> Void)?
    func authorize() async -> Bool {
        authorizations += 1
        await authorizeGate?()
        return permitted
    }
    func listen(_ receive: @escaping @MainActor (LocalSpeechEvent) -> Void) {
        listens += 1
        self.receive = receive
    }
    func stopListening() { listeningStops += 1 }
    func speak(_ text: String, finished: @escaping @MainActor () -> Void) {
        said.append(text)
        self.finished = finished
    }
    func stopSpeaking() { speakingStops += 1 }
}

@MainActor
final class LocalSpeechLoopTests: XCTestCase {
    private func conversation(_ driver: FakeLocalSpeech, mode: String? = "local_turns", native: String? = nil) -> LocalConversationModel {
        let model = LocalConversationModel(services: LocalConversationServices(
            capability: { SkipVoiceState(available: false, mode: mode) }, nativeUnavailable: { native }, driver: { driver }))
        model.isCurrent = { true }
        return model
    }

    func testLegacyAvailableFlagAndUnknownModesNeverRequestPermissions() async {
        for mode in [nil, "hosted", "unknown"] as [String?] {
            let driver = FakeLocalSpeech()
            let model = LocalConversationModel(services: LocalConversationServices(
                capability: { SkipVoiceState(available: true, mode: mode) }, nativeUnavailable: { nil }, driver: { driver }))
            model.isCurrent = { true }
            await model.refreshAvailability(localReady: true)
            await model.start()
            XCTAssertFalse(model.isOnCall)
            XCTAssertNotNil(model.unavailable)
            XCTAssertEqual(driver.authorizations, 0)
            XCTAssertEqual(driver.listens, 0)
        }
    }

    func testNativeSupportAndCurrentLocalProviderAreBothRequired() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver, native: "On-device recognition unavailable")
        await model.start()
        XCTAssertEqual(driver.authorizations, 0)
        XCTAssertFalse(model.canStart)
        let localLost = conversation(driver)
        localLost.isCurrent = { false }
        await localLost.start()
        XCTAssertEqual(driver.authorizations, 0)
    }

    func testAvailabilityReadsDoNotOpenAudioOrAskPermission() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        await model.refreshAvailability(localReady: true)
        XCTAssertTrue(model.canStart)
        XCTAssertEqual(driver.authorizations, 0)
        XCTAssertEqual(driver.listens, 0)
    }

    func testFinalSpeechAsksOnceAndPausesRecognitionDuringSynthesis() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        var questions: [String] = []
        model.ask = { text, partial in questions.append(text); partial("Partial"); return "The final answer" }
        await model.start()
        driver.receive?(.partial("What needs"))
        XCTAssertTrue(questions.isEmpty)
        driver.receive?(.utterance("What needs me?"))
        let spoken = await eventually { driver.said == ["The final answer"] }
        XCTAssertTrue(spoken)
        XCTAssertEqual(questions, ["What needs me?"])
        XCTAssertEqual(model.phase, .speaking)
        XCTAssertGreaterThan(driver.listeningStops, 0)
        driver.finished?()
        XCTAssertEqual(model.phase, .listening)
        model.end()
    }

    func testSpeechBargeInCancelsThePendingTurnWithoutRetry() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        var questions: [String] = []
        var cancellations = 0
        model.ask = { text, _ in
            questions.append(text)
            if text == "First" {
                do { try await Task.sleep(for: .seconds(60)) }
                catch { cancellations += 1; throw error }
            }
            return "Answer to \(text)"
        }
        await model.start()
        driver.receive?(.utterance("First"))
        let started = await eventually { questions.count == 1 }
        XCTAssertTrue(started)
        driver.receive?(.partial("Second"))
        driver.receive?(.utterance("Second"))
        let spoken = await eventually { driver.said == ["Answer to Second"] }
        XCTAssertTrue(spoken)
        XCTAssertEqual(questions, ["First", "Second"])
        XCTAssertEqual(cancellations, 1)
        model.end()
    }

    func testExplicitInterruptionStopsSpeechAndIgnoresItsLateCompletion() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        model.ask = { _, _ in "Answer" }
        await model.start()
        driver.receive?(.utterance("Question"))
        let spoken = await eventually { model.phase == .speaking }
        XCTAssertTrue(spoken)
        let lateCompletion = driver.finished
        model.interrupt()
        let listens = driver.listens
        lateCompletion?()
        XCTAssertEqual(model.phase, .listening)
        XCTAssertEqual(driver.listens, listens)
        XCTAssertGreaterThan(driver.speakingStops, 0)
        model.end()
    }

    func testEndCancelsProviderAndRejectsLateProgressOrSpeech() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        var update: (@MainActor (String) -> Void)?
        var requests = 0
        model.ask = { _, partial in
            requests += 1
            update = partial
            try await Task.sleep(for: .seconds(60))
            return "Late answer"
        }
        await model.start()
        driver.receive?(.utterance("Question"))
        let started = await eventually { requests == 1 }
        XCTAssertTrue(started)
        let oldRecognition = driver.receive
        model.end()
        update?("Late partial")
        oldRecognition?(.utterance("Late speech"))
        await Task.yield()
        XCTAssertEqual(model.phase, .idle)
        XCTAssertTrue(model.partial.isEmpty)
        XCTAssertTrue(driver.said.isEmpty)
        XCTAssertEqual(requests, 1)
    }

    func testIdentityDriftDuringPermissionRequestNeverStartsRecording() async {
        let driver = FakeLocalSpeech()
        var current = true
        driver.authorizeGate = { current = false }
        let model = conversation(driver)
        model.isCurrent = { current }
        await model.start()
        XCTAssertEqual(model.phase, .idle)
        XCTAssertEqual(driver.listens, 0)
    }

    func testPermissionDenialStartsNeitherAudioNorProvider() async {
        let driver = FakeLocalSpeech()
        driver.permitted = false
        let model = conversation(driver)
        var requests = 0
        model.ask = { _, _ in requests += 1; return "Should not run" }
        await model.start()
        XCTAssertEqual(model.phase, .idle)
        XCTAssertNotNil(model.error)
        XCTAssertEqual(driver.listens, 0)
        XCTAssertEqual(requests, 0)
        let dictation = LocalDictationModel(services: LocalDictationServices(unavailable: { nil }, driver: { driver }))
        await dictation.start(current: { true }, append: { _ in requests += 1 })
        XCTAssertFalse(dictation.isOn)
        XCTAssertEqual(driver.listens, 0)
        XCTAssertEqual(requests, 0)
    }

    func testRecognitionFailureEndsTheCallWithoutAutomaticRetry() async {
        let driver = FakeLocalSpeech()
        let model = conversation(driver)
        await model.start()
        driver.receive?(.failed("Recognition stopped"))
        XCTAssertEqual(model.phase, .idle)
        XCTAssertEqual(model.error, "Recognition stopped")
        XCTAssertEqual(driver.authorizations, 1)
        XCTAssertEqual(driver.listens, 1)
    }

    func testDictationAppendsOnlyFinalTextAndDoesNotAutoSend() async {
        let driver = FakeLocalSpeech()
        let model = LocalDictationModel(services: LocalDictationServices(unavailable: { nil }, driver: { driver }))
        var appended: [String] = []
        await model.start(current: { true }, append: { appended.append($0) })
        driver.receive?(.partial("Draft"))
        XCTAssertTrue(appended.isEmpty)
        driver.receive?(.utterance("Draft phrase"))
        model.stop()
        XCTAssertEqual(appended, ["Draft phrase"])
        XCTAssertFalse(model.isOn)
        XCTAssertTrue(driver.said.isEmpty)
    }

    func testDictationRejectsOldOwnerAndOldRecognitionCallbacks() async {
        let driver = FakeLocalSpeech()
        let model = LocalDictationModel(services: LocalDictationServices(unavailable: { nil }, driver: { driver }))
        var current = true
        var appended: [String] = []
        await model.start(current: { current }, append: { appended.append($0) })
        let stale = driver.receive
        current = false
        stale?(.utterance("Old private words"))
        current = true
        await model.start(current: { current }, append: { appended.append($0) })
        stale?(.utterance("Retired words"))
        driver.receive?(.utterance("New draft"))
        XCTAssertEqual(appended, ["New draft"])
    }

    func testDictationCancelWhileAuthorizingAndManualStopAreFinal() async {
        let driver = FakeLocalSpeech()
        let model = LocalDictationModel(services: LocalDictationServices(unavailable: { nil }, driver: { driver }))
        var release: CheckedContinuation<Void, Never>?
        driver.authorizeGate = { await withCheckedContinuation { release = $0 } }
        var appended: [String] = []
        let starting = Task { await model.start(current: { true }, append: { appended.append($0) }) }
        let pending = await eventually { release != nil }
        XCTAssertTrue(pending)
        model.cancel()
        release?.resume()
        await starting.value
        XCTAssertEqual(driver.listens, 0)
        XCTAssertTrue(appended.isEmpty)
        driver.authorizeGate = nil
        await model.start(current: { true }, append: { appended.append($0) })
        driver.receive?(.partial("Keep these words"))
        let stale = driver.receive
        model.stop()
        model.stop()
        stale?(.utterance("Do not append this"))
        XCTAssertEqual(appended, ["Keep these words"])
    }

    func testEndAndOwnerDriftEraseHeardWordsAndErrors() async {
        let speech = FakeLocalSpeech()
        let model = conversation(speech)
        var current = true
        model.isCurrent = { current }
        await model.start()
        speech.receive?(.partial("Private old words"))
        speech.receive?(.failed("Private old error"))
        XCTAssertNotNil(model.error)
        model.end()
        XCTAssertTrue(model.heard.isEmpty)
        XCTAssertTrue(model.partial.isEmpty)
        XCTAssertNil(model.error)
        await model.start()
        let stale = speech.receive
        speech.receive?(.partial("Another owner's words"))
        current = false
        stale?(.partial("Retired words"))
        XCTAssertFalse(model.isOnCall)
        XCTAssertTrue(model.heard.isEmpty)
        XCTAssertNil(model.error)
    }

    func testDictationCancelAndOwnerDriftEraseHeardWordsAndErrors() async {
        let speech = FakeLocalSpeech()
        let model = LocalDictationModel(services: LocalDictationServices(unavailable: { nil }, driver: { speech }))
        var current = true
        await model.start(current: { current }, append: { _ in XCTFail("retired dictation must not append") })
        speech.receive?(.partial("Private old words"))
        model.cancel()
        XCTAssertTrue(model.heard.isEmpty)
        XCTAssertNil(model.error)
        await model.start(current: { current }, append: { _ in XCTFail("failed dictation must not append") })
        speech.receive?(.failed("Private old error"))
        XCTAssertNotNil(model.error)
        model.cancel()
        XCTAssertNil(model.error)
        await model.start(current: { current }, append: { _ in XCTFail("next owner must not receive old words") })
        speech.receive?(.partial("More private words"))
        current = false
        speech.receive?(.partial("Late private words"))
        XCTAssertTrue(model.heard.isEmpty)
        XCTAssertNil(model.error)
    }

    func testEndImmediatelyRetiresPendingCapabilityChecks() async {
        for starting in [false, true] {
            let speech = FakeLocalSpeech()
            var release: CheckedContinuation<SkipVoiceState, Never>?
            let model = LocalConversationModel(services: LocalConversationServices(
                capability: { await withCheckedContinuation { release = $0 } }, nativeUnavailable: { nil }, driver: { speech }))
            model.isCurrent = { true }
            let pending = Task {
                if starting { await model.start() }
                else { await model.refreshAvailability(localReady: true) }
            }
            let checking = await eventually { release != nil }
            XCTAssertTrue(checking)
            model.end()
            XCTAssertEqual(model.phase, .idle)
            XCTAssertFalse(model.unavailable?.contains("Checking") == true)
            XCTAssertTrue(model.heard.isEmpty)
            XCTAssertNil(model.error)
            release?.resume(returning: SkipVoiceState(available: false, mode: "local_turns"))
            await pending.value
            XCTAssertFalse(model.canStart)
            XCTAssertEqual(speech.authorizations, 0)
            XCTAssertEqual(speech.listens, 0)
        }
    }

    func testAvailabilityRefreshKeepsAnActiveCallsTooltipStable() async {
        let speech = FakeLocalSpeech()
        var reads = 0
        var release: CheckedContinuation<SkipVoiceState, Never>?
        let model = LocalConversationModel(services: LocalConversationServices(capability: {
            reads += 1
            if reads == 1 { return SkipVoiceState(available: false, mode: "local_turns") }
            return await withCheckedContinuation { release = $0 }
        }, nativeUnavailable: { nil }, driver: { speech }))
        model.isCurrent = { true }
        await model.start()
        let pending = Task { await model.refreshAvailability(localReady: true) }
        let checking = await eventually { release != nil }
        XCTAssertTrue(checking)
        XCTAssertNil(model.unavailable)
        XCTAssertEqual(model.phase, .listening)
        release?.resume(returning: SkipVoiceState(available: false, mode: "local_turns"))
        await pending.value
        XCTAssertNil(model.unavailable)
        model.end()
    }

    func testRecognitionTimeoutDoesNotCancelAnInflightAnswer() async {
        let speech = FakeLocalSpeech()
        let model = conversation(speech)
        var answer: CheckedContinuation<String, Never>?
        var cancelled = false
        model.ask = { _, _ in
            let text = await withCheckedContinuation { answer = $0 }
            cancelled = Task.isCancelled
            return text
        }
        await model.start()
        speech.receive?(.utterance("Question already submitted"))
        let asked = await eventually { answer != nil }
        XCTAssertTrue(asked)
        speech.receive?(.failed("On-device speech recognition stopped. Try again when you're ready."))
        XCTAssertEqual(model.phase, .thinking)
        XCTAssertTrue(model.heard.isEmpty)
        XCTAssertNotNil(model.error)
        answer?.resume(returning: "The current answer")
        let spoken = await eventually { speech.said == ["The current answer"] }
        XCTAssertTrue(spoken)
        XCTAssertFalse(cancelled)
        XCTAssertNil(model.error)
        speech.finished?()
        XCTAssertEqual(model.phase, .listening)
        model.end()
    }

}
