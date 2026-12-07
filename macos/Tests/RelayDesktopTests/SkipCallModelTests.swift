import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// A call with Skip against a fake connection and core: what GPT-Live is
/// handed, what needs the person's yes, and how a call ends and is reported.
@MainActor
final class SkipCallModelTests: XCTestCase {
    /// Everything the call did, in order.
    private final class Log {
        var lines: [String] = []
        var sent: [[String: Any]] = []
        var reports: [SkipVoiceUsageParams] = []
        var asked: [String] = []
        var history: [SkipTurn] = []
    }

    private final class FakeTransport: SkipVoiceTransport {
        let log: Log
        var onEvent: (([String: Any]) -> Void)?
        var onDisconnect: (() -> Void)?
        var open = true

        init(log: Log) { self.log = log }
        func makeOffer() async throws -> String { "v=0 offer" }
        func accept(answer: String) async throws { log.lines.append("accept \(answer)") }
        func send(_ event: [String: Any]) -> Bool {
            guard open else { return false }
            log.sent.append(event)
            return true
        }
        func tearDown() {
            open = false
            log.lines.append("tear down")
        }
    }

    private struct Setup {
        let call: SkipCallModel
        let log: Log
        let transport: FakeTransport
    }

    private func setup(
        available: Bool = true,
        microphone: Bool = true,
        start: ((SkipVoiceStartParams) async throws -> SkipVoiceCall)? = nil,
        reached: @escaping (SkipVoiceUsageParams) -> Bool = { _ in true },
        answer: @escaping (String) async throws -> String = { _ in "**fix-ci** waits on CI. Rerun it.\nACTIONS: []" },
        parts: [String] = [],
        afterPart: @escaping (Int, Log) -> Void = { _, _ in }
    ) -> Setup {
        let log = Log()
        let transport = FakeTransport(log: log)
        let services = SkipCallServices(
            state: { SkipVoiceState(available: available, reason: available ? nil : "Not on this computer.") },
            start: start ?? { params in
                log.history = params.history
                log.lines.append("start \(params.sdp)")
                return SkipVoiceCall(remainingSeconds: 600, sdp: "v=0 answer", sessionId: "rtc_1")
            },
            report: { params in
                guard reached(params) else { throw CoreError.closed }
                log.reports.append(params)
                log.lines.append("report \(params.sessionId)")
                return SkipVoiceUsage(reported: true)
            },
            transport: { transport },
            microphone: { microphone }
        )
        let call = SkipCallModel(services: services)
        call.ask = { text, partial in
            log.asked.append(text)
            // The answer so far, as the core reads it while Skip writes it.
            for (index, part) in parts.enumerated() {
                await partial(part)
                afterPart(index, log)
            }
            return try await answer(text)
        }
        call.history = { [SkipTurn(content: "Two sessions.", role: "assistant")] }
        return Setup(call: call, log: log, transport: transport)
    }

    private func speak(_ words: String, at ms: Int, to call: SkipCallModel) {
        call.handle(["type": "session.input_transcript.delta", "delta": words, "start_ms": ms])
    }

    private func delegate(_ id: String, at ms: Int, to call: SkipCallModel) {
        call.handle(["type": "session.delegation.created", "offset_ms": ms, "delegation": ["id": id]])
    }

    private func delegateWithoutOffset(_ id: String, to call: SkipCallModel) {
        call.handle(["type": "session.delegation.created", "delegation": ["id": id]])
    }

    private func commentary(_ log: Log) -> [String] {
        log.sent.filter { $0["type"] as? String == "session.commentary.append" }.compactMap { $0["content"] as? String }
    }

    func testAPageQuestionIsAskedOfSkipAndItsAnswerIsHandedBackToSay() async {
        let s = setup()
        await s.call.start()
        XCTAssertEqual(s.call.phase, .live)
        XCTAssertEqual(s.log.lines, ["start v=0 offer", "accept v=0 answer"])
        XCTAssertEqual(s.log.history.map(\.content), ["Two sessions."], "the call starts knowing the page")

        speak("What needs ", at: 100, to: s.call)
        speak("me here?", at: 400, to: s.call)
        delegate("d1", at: 500, to: s.call)
        let said = await eventually { !commentary(s.log).isEmpty }
        XCTAssertTrue(said)
        XCTAssertEqual(s.log.asked, ["What needs me here?"])
        XCTAssertEqual(commentary(s.log), ["fix-ci waits on CI.", "Rerun it."])
        XCTAssertTrue(s.log.sent.allSatisfy { $0["delegation_id"] as? String == "d1" })
        XCTAssertEqual(s.log.sent.first?["type"] as? String, "session.thinking.append")

        // The same delegation again is not asked twice; the next request is
        // only what was said after the first.
        delegate("d1", at: 500, to: s.call)
        speak("And after that?", at: 900, to: s.call)
        delegate("d2", at: 1000, to: s.call)
        let second = await eventually { s.log.asked.count == 2 }
        XCTAssertTrue(second)
        XCTAssertEqual(s.log.asked.last, "And after that?")

        s.call.handle(["type": "session.output_transcript.delta", "delta": "fix-ci"])
        let marks = s.call.timings["d1"]?.marks.keys.map(\.rawValue).sorted()
        XCTAssertEqual(marks, ["answered", "ask_sent", "delegated", "speech_ended", "spoken"])
    }

    func testARequestToChangeSomethingWaitsForTheYes() async {
        let s = setup()
        await s.call.start()
        speak("Merge the fix-ci branch.", at: 100, to: s.call)
        delegate("d1", at: 200, to: s.call)
        XCTAssertEqual(s.call.confirmation?.text, "Merge the fix-ci branch.")
        XCTAssertEqual(s.log.asked, [])

        s.call.decline()
        XCTAssertEqual(commentary(s.log), [SkipVoiceCopy.confirmCancelled])
        XCTAssertEqual(s.log.asked, [])

        speak("Deploy it.", at: 300, to: s.call)
        delegate("d2", at: 400, to: s.call)
        s.call.confirm()
        let asked = await eventually { s.log.asked == ["Deploy it."] }
        XCTAssertTrue(asked)
    }

    func testASpokenYesOrNoSettlesTheRequestWaitingForIt() async {
        let s = setup()
        await s.call.start()
        speak("Merge fix-ci.", at: 100, to: s.call)
        delegate("d1", at: 200, to: s.call)
        speak("Yes.", at: 300, to: s.call)
        delegate("d2", at: 400, to: s.call)
        let asked = await eventually { s.log.asked == ["Merge fix-ci."] }
        XCTAssertTrue(asked, "the yes confirms the first request; it is not asked itself")
        XCTAssertNil(s.call.confirmation)
        let byDelegation = { (id: String) in
            s.log.sent.filter { $0["delegation_id"] as? String == id && $0["type"] as? String == "session.commentary.append" }
                .compactMap { $0["content"] as? String }
        }
        XCTAssertEqual(byDelegation("d2"), [SkipVoiceCopy.asking])

        speak("Deploy it.", at: 500, to: s.call)
        delegate("d3", at: 600, to: s.call)
        speak("No, cancel.", at: 700, to: s.call)
        delegate("d4", at: 800, to: s.call)
        XCTAssertNil(s.call.confirmation)
        XCTAssertEqual(byDelegation("d3"), [SkipVoiceCopy.confirmCancelled])
        XCTAssertEqual(byDelegation("d4"), [SkipVoiceCopy.okay])

        // Another question instead: the waiting one is left unasked and
        // said so, and the new one is asked.
        speak("Delete the docs branch.", at: 900, to: s.call)
        delegate("d5", at: 1000, to: s.call)
        speak("What needs me here?", at: 1100, to: s.call)
        delegate("d6", at: 1200, to: s.call)
        XCTAssertEqual(byDelegation("d5"), [SkipVoiceCopy.confirmCancelled])
        let next = await eventually { s.log.asked.last == "What needs me here?" }
        XCTAssertTrue(next)
        XCTAssertFalse(s.log.asked.contains("Delete the docs branch."))
    }

    func testASecondPressWhileStartingStartsNoSecondCall() async {
        let s = setup()
        async let first: Void = s.call.start()
        async let second: Void = s.call.start()
        _ = await (first, second)
        XCTAssertEqual(s.log.lines.filter { $0.hasPrefix("start") }.count, 1)
        XCTAssertEqual(s.call.phase, .live)
    }

    func testNothingHeardIsSaidAndNotAsked() async {
        let s = setup()
        await s.call.start()
        delegate("d1", at: 100, to: s.call)
        XCTAssertEqual(commentary(s.log), [SkipVoiceCopy.couldNotHear])
        XCTAssertEqual(s.log.asked, [])
    }

    func testHangingUpClosesTheConnectionBeforeReportingTheLength() async {
        let s = setup()
        await s.call.start()
        s.call.handle(["type": "session.usage.updated", "usage": ["seconds": 61.5]])
        await s.call.end()
        XCTAssertEqual(s.log.lines.suffix(2), ["tear down", "report rtc_1"])
        XCTAssertEqual(s.log.reports.map(\.seconds), [61.5])
        XCTAssertEqual(s.call.phase, .idle)
        // An answer arriving after the hang-up is not said.
        XCTAssertFalse(s.transport.send(["type": "x"]))
    }

    /// A hang-up's length that never reached the core is sent again before
    /// the next call starts, so the core never bills the ended call as one
    /// left open for its whole age.
    func testALengthThatMissedTheCoreIsSentBeforeTheNextCall() async {
        var reachable = false
        let s = setup(reached: { _ in reachable })
        await s.call.start()
        s.call.handle(["type": "session.usage.updated", "usage": ["seconds": 42]])
        await s.call.end()
        XCTAssertEqual(s.log.reports.count, 0)
        XCTAssertEqual(s.call.unreported.map(\.seconds), [42])

        // Still out of reach: kept, once.
        await s.call.refreshAvailability()
        XCTAssertEqual(s.call.unreported.map(\.sessionId), ["rtc_1"])

        reachable = true
        await s.call.start()
        XCTAssertEqual(s.log.reports.map(\.seconds), [42])
        XCTAssertTrue(s.call.unreported.isEmpty)
        let reportedFirst = s.log.lines.firstIndex(of: "report rtc_1")
        let started = s.log.lines.lastIndex(of: "start v=0 offer")
        XCTAssertNotNil(reportedFirst)
        XCTAssertLessThan(reportedFirst ?? .max, started ?? .min, "reported before the next call starts")
    }

    /// GPT-Live may hand over a request without saying where it ends: it
    /// takes what was said, and the next request still hears what follows.
    func testARequestWithoutAnOffsetLeavesLaterWordsForTheNext() async {
        let s = setup()
        await s.call.start()
        speak("What needs me?", at: 100, to: s.call)
        delegateWithoutOffset("d1", to: s.call)
        let first = await eventually { s.log.asked == ["What needs me?"] }
        XCTAssertTrue(first)
        speak("And fix-ci?", at: 300, to: s.call)
        delegateWithoutOffset("d2", to: s.call)
        let second = await eventually { s.log.asked == ["What needs me?", "And fix-ci?"] }
        XCTAssertTrue(second, "\(s.log.asked)")
        XCTAssertFalse(commentary(s.log).contains(SkipVoiceCopy.couldNotHear))
    }

    func testGptLiveClosingTheCallEndsIt() async {
        let s = setup()
        await s.call.start()
        s.call.handle(["type": "session.closed", "usage": ["seconds": 12]])
        let ended = await eventually { s.call.phase == .idle }
        XCTAssertTrue(ended)
        XCTAssertEqual(s.log.reports.map(\.seconds), [12])
    }

    func testALostConnectionEndsTheCallAndSaysSo() async {
        let s = setup()
        await s.call.start()
        s.transport.onDisconnect?()
        let ended = await eventually { s.call.phase == .idle }
        XCTAssertTrue(ended)
        XCTAssertEqual(s.call.error, SkipVoiceCopy.lost)
        XCTAssertEqual(s.log.reports.count, 1)
    }

    func testHangingUpWhileCloudStartsTheCallEndsThatCallToo() async {
        let gate = AsyncGate()
        var call: SkipCallModel!
        let s = setup(start: { _ in
            await gate.wait()
            return SkipVoiceCall(sdp: "v=0 answer", sessionId: "rtc_late")
        })
        call = s.call
        let starting = Task { await call.start() }
        let connecting = await eventually { call.phase == .connecting }
        XCTAssertTrue(connecting)
        await call.end()
        await gate.open()
        await starting.value
        XCTAssertEqual(s.log.reports.map(\.sessionId), ["rtc_late"])
        XCTAssertEqual(s.log.reports.map(\.seconds), [0])
        XCTAssertEqual(s.log.lines.filter { $0 == "tear down" }.count, 2)
        XCTAssertFalse(s.log.lines.contains("accept v=0 answer"))
    }

    func testAFailedStartReportsNothingItNeverStarted() async {
        let s = setup(start: { _ in throw SkipCallError("Too many voice calls are already running") })
        await s.call.start()
        XCTAssertEqual(s.call.phase, .idle)
        XCTAssertEqual(s.call.error, "Too many voice calls are already running")
        XCTAssertEqual(s.log.reports.count, 0)
        XCTAssertEqual(s.log.lines, ["tear down"])
    }

    func testUnavailableOrNoMicrophoneStartsNothing() async {
        let off = setup(available: false)
        await off.call.start()
        XCTAssertEqual(off.call.error, "Not on this computer.")
        XCTAssertEqual(off.call.unavailable, "Not on this computer.")
        XCTAssertEqual(off.log.lines, [])

        let deaf = setup(microphone: false)
        await deaf.call.start()
        XCTAssertEqual(deaf.call.error, SkipVoiceCopy.microphoneDenied)
        XCTAssertEqual(deaf.call.phase, .idle)
        XCTAssertEqual(deaf.log.lines, [])
    }

    func testAStreamedAnswerIsSaidASentenceAtATimeAndNeverTwice() async {
        var saidBeforeTheEnd: [[String]] = []
        let s = setup(
            answer: { _ in "**fix-ci** waits on CI. Rerun it." },
            parts: [
                "**fix-ci** waits",
                "**fix-ci** waits on CI. Rer",
                "**fix-ci** waits on CI. Rerun it.\nACT",
                "**fix-ci** waits on CI. Rerun it.\nACTIONS: []",
            ],
            afterPart: { _, log in
                saidBeforeTheEnd.append(log.sent
                    .filter { $0["type"] as? String == "session.commentary.append" }
                    .compactMap { $0["content"] as? String })
            }
        )
        await s.call.start()
        speak("Why is fix-ci stuck?", at: 100, to: s.call)
        delegate("d1", at: 200, to: s.call)
        let answered = await eventually { s.call.timings["d1"]?.marks[.answered] != nil }
        XCTAssertTrue(answered)
        XCTAssertEqual(saidBeforeTheEnd, [
            [],
            ["fix-ci waits on CI."],
            ["fix-ci waits on CI.", "Rerun it."],
            ["fix-ci waits on CI.", "Rerun it."],
        ], "each sentence is said once it is complete, and the ACTIONS line never")
        XCTAssertEqual(commentary(s.log), ["fix-ci waits on CI.", "Rerun it."], "the whole answer says nothing twice")
        let marks = s.call.timings["d1"]?.marks
        XCTAssertNotNil(marks?[.firstText])
        XCTAssertLessThanOrEqual(marks![.spoken]!, marks![.answered]!)
    }

    func testHangingUpStopsTheAnswerBeingAsked() async {
        let log = Log()
        let s = setup(
            answer: { _ in
                do {
                    try await Task.sleep(nanoseconds: 5_000_000_000)
                } catch {
                    log.lines.append("stopped")
                    throw error
                }
                return "Too late."
            },
            parts: ["It is "]
        )
        await s.call.start()
        speak("Why is fix-ci stuck?", at: 100, to: s.call)
        delegate("d1", at: 200, to: s.call)
        let asked = await eventually { !s.log.asked.isEmpty }
        XCTAssertTrue(asked)
        await s.call.end()
        let stopped = await eventually { log.lines.contains("stopped") }
        XCTAssertTrue(stopped, "the answer being asked is stopped on hang-up")
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertFalse(commentary(s.log).contains("Too late."))
        XCTAssertNil(s.call.timings["d1"]?.marks[.answered])
    }

    func testAStreamedAnswerHoldsBackCommandsAndKeepsTheCap() {
        var answer = SkipVoiceAnswerStream()
        XCTAssertEqual(answer.receive("It needs you.\nSUGG"), ["It needs you."])
        XCTAssertEqual(answer.receive("It needs you.\nSUGGESTIONS: Why? Next?"), [])
        XCTAssertEqual(answer.finish("It needs you."), [])

        var long = SkipVoiceAnswerStream()
        let sentence = "This sentence is forty characters long. "
        let first = long.receive(String(repeating: sentence, count: 10))
        let rest = long.finish(String(repeating: sentence, count: 30))
        XCTAssertEqual(rest.last, SkipVoiceCopy.restInPanel)
        XCTAssertEqual(first + rest, SkipVoiceSpeech.chunks(String(repeating: sentence, count: 30)))

        var changed = SkipVoiceAnswerStream()
        XCTAssertEqual(changed.receive("It waits. "), ["It waits."])
        XCTAssertEqual(changed.finish("Something else entirely."), [SkipVoiceCopy.restInPanel],
                       "an answer that no longer begins with what was said is not said again")
    }

    func testAnswersAreSaidWithoutMarkupOrSkipsListsAndCapped() {
        let answer = """
        - **fix-ci** waits on [CI](https://ci.example). It needs you.
        `docs` is idle.
        ACTIONS: [{"do":"open_sessions"}]
        SUGGESTIONS: Why? | Next?
        """
        XCTAssertEqual(SkipVoiceSpeech.chunks(answer), ["fix-ci waits on CI.", "It needs you.", "docs is idle."])
        let long = String(repeating: "This sentence is forty characters long. ", count: 30)
        let chunks = SkipVoiceSpeech.chunks(long)
        XCTAssertEqual(chunks.last, SkipVoiceCopy.restInPanel)
        XCTAssertLessThanOrEqual(chunks.dropLast().joined().count, SkipVoiceSpeech.limit)
    }
}

/// Holds a fake Cloud answer until the test lets it go.
private actor AsyncGate {
    private var waiters: [CheckedContinuation<Void, Never>] = []
    private var isOpen = false

    func wait() async {
        if isOpen { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func open() {
        isOpen = true
        waiters.forEach { $0.resume() }
        waiters = []
    }
}
