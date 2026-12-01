import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// The Skip panel's model against a fake core: summaries keep a page's
/// questions, and another person or workspace reads the page again.
/// `gtk/tests/linux_app_gtk/skip_panel.rs` covers GTK the same way.
@MainActor
final class SkipPanelModelTests: XCTestCase {
    private let page = SkipPageSnapshot(key: "sessions|", title: "Sessions", text: "- fix-ci (claude)")

    /// A core whose summaries are numbered: "Summary 1", "Summary 2", ….
    private func core() -> FakeCore {
        let core = FakeCore()
        let summaries = Counter()
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        core.on("skip_panel.ask") { params in
            let spoken = params["spoken"] as? Bool == true
            let message = params["question"] is String
                ? (spoken ? "It's waiting on CI." : "It waits on CI.")
                : "Summary \(summaries.next())"
            return ["message": message, "suggestions": [String](), "actions": [[String: Any]]()]
        }
        return core
    }

    private func model(_ core: FakeCore) -> SkipPanelModel {
        let defaults = UserDefaults(suiteName: "skip-panel-\(UUID().uuidString)")!
        return SkipPanelModel(client: CoreClient(socketPath: core.path), defaults: defaults)
    }

    func testSummarizingAgainKeepsThePagesQuestionsAndAnswers() async {
        let core = core()
        defer { core.stop() }
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary == "Summary 1" }
        XCTAssertTrue(summarized)
        await model.ask("Why is fix-ci stuck?")
        XCTAssertEqual(model.thread?.turns.map(\.content), ["Why is fix-ci stuck?", "It waits on CI."])

        await model.summarize()
        XCTAssertEqual(model.thread?.summary, "Summary 2")
        XCTAssertEqual(model.thread?.turns.map(\.content), ["Why is fix-ci stuck?", "It waits on CI."])
        XCTAssertEqual(model.thread?.asking, false)
    }

    func testAnotherIdentityForgetsThePageAndReadsItAgain() async {
        let core = core()
        defer { core.stop() }
        let model = model(core)
        let first = Task { await model.run(identity: "site|me|ws") }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)
        await model.ask("Why?")
        first.cancel()

        let second = Task { await model.run(identity: "site|someone-else|ws") }
        defer { second.cancel() }
        let again = await eventually(5) { model.thread?.summary == "Summary 2" }
        XCTAssertTrue(again, "the page is summarized again, not left reading")
        XCTAssertEqual(model.thread?.turns ?? [], [], "the earlier person's questions are gone")
    }

    func testASpokenQuestionJoinsThePagesConversationLikeATypedOne() async {
        let core = core()
        defer { core.stop() }
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)
        let said = try? await model.askSpoken("Why is fix-ci stuck?")
        XCTAssertEqual(said, "It's waiting on CI.", "a spoken question asks for a short answer to say")
        XCTAssertEqual(model.thread?.turns.map(\.content), ["Why is fix-ci stuck?", "It's waiting on CI."])
        XCTAssertEqual(model.earlierTurns().first?.content, "Summary 1", "a call starts knowing the summary")
    }

    func testASpokenQuestionIsReadAsSkipWritesIt() async {
        let core = core()
        defer { core.stop() }
        let asked = Counter()
        core.on("skip_panel.ask_stream") { params in
            XCTAssertEqual(params["spoken"] as? Bool, true)
            _ = asked.next()
            return ["id": "q1"]
        }
        core.on("skip_panel.ask_read") { params in
            XCTAssertEqual(params["id"] as? String, "q1")
            switch params["seen"] as? Int ?? 0 {
            case 0: return ["seq": 1, "text": "It's waiting", "tool": NSNull(), "answer": NSNull()]
            default:
                return ["seq": 2, "text": "It's waiting on CI.", "tool": NSNull(), "answer":
                    ["message": "It's waiting on CI.", "suggestions": [String](), "actions": [[String: Any]]()]]
            }
        }
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)
        var partials: [String] = []
        let said = try? await model.askSpoken("Why is fix-ci stuck?") { partials.append($0) }
        XCTAssertEqual(said, "It's waiting on CI.")
        XCTAssertEqual(partials, ["It's waiting"])
        XCTAssertEqual(asked.next(), 2, "asked once, as it is written")
        XCTAssertEqual(model.thread?.turns.map(\.content), ["Why is fix-ci stuck?", "It's waiting on CI."])
    }

    func testAFailedOrStoppedReadStopsTheQuestionAtTheCore() async {
        let core = core()
        defer { core.stop() }
        let cancelled = Recorder()
        let reads = Counter()
        core.on("skip_panel.ask_stream") { _ in ["id": "q\(reads.next())"] }
        core.on("skip_panel.ask_cancel") { params in
            cancelled.add(params["id"] as? String ?? "")
            return [String: Any]()
        }
        // The first question's read fails; the second's never ends.
        core.on("skip_panel.ask_read") { params in
            if params["id"] as? String == "q1" {
                throw FakeCore.Failure(kind: "cloud_failed", message: "Skip could not answer.")
            }
            Thread.sleep(forTimeInterval: 0.05)
            return ["seq": 1, "text": "It is ", "tool": NSNull(), "answer": NSNull()]
        }
        let open: [String: Any] = ["kind": "search_sessions", "query": "fix-ci", "label": NSNull(),
                                   "session_id": NSNull(), "pane": NSNull(), "show": NSNull(), "layout": NSNull()]
        core.on("skip_panel.ask") { _ in
            ["message": "Summary", "suggestions": [String](), "actions": [open]]
        }
        let model = model(core)
        var performed: [SkipAppAction] = []
        model.perform = { action in
            performed.append(action)
            return true
        }
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)

        let failed = try? await model.askSpoken("Why?") { _ in }
        XCTAssertNil(failed)
        let failedStopped = await eventually { cancelled.values == ["q1"] }
        XCTAssertTrue(failedStopped, "a failed read stops the question")
        XCTAssertEqual(model.thread?.error, "Skip could not answer.")

        var partials: [String] = []
        let asking = Task { try await model.askSpoken("And now?") { partials.append($0) } }
        let started = await eventually { !partials.isEmpty }
        XCTAssertTrue(started)
        asking.cancel()
        let result = await asking.result
        XCTAssertThrowsError(try result.get())
        let stopped = await eventually { cancelled.values == ["q1", "q2"] }
        XCTAssertTrue(stopped, "a hung-up question is stopped at the core")
        XCTAssertEqual(model.thread?.turns.map(\.content), [], "nothing is added for it")
        XCTAssertEqual(model.thread?.asking, false)
        XCTAssertNil(model.thread?.error, "hanging up is not an error")
        XCTAssertEqual(performed, [], "no action runs after hanging up")
    }

    func testASpokenAnswersNavigationRunsOnceThroughTheCheckedPath() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        core.on("skip_panel.ask") { params in
            guard params["question"] is String else {
                return ["message": "Summary", "suggestions": [String](), "actions": [[String: Any]]()]
            }
            let open: [String: Any] = ["kind": "search_sessions", "query": "fix-ci", "label": NSNull(),
                                       "session_id": NSNull(), "pane": NSNull(), "show": NSNull(), "layout": NSNull()]
            return ["message": "Searching.", "suggestions": [String](), "actions": [open]]
        }
        let model = model(core)
        var performed: [SkipAppAction] = []
        model.perform = { action in
            performed.append(action)
            return true
        }
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)
        _ = try? await model.askSpoken("Find fix-ci")
        XCTAssertEqual(performed.map(\.kind), [.searchSessions])
        XCTAssertEqual(performed.first?.query, "fix-ci")
        XCTAssertEqual(model.threads[page.key]?.done, ["Skip: Search sessions for “fix-ci”"])
    }

    func testAnotherAccountOrWorkspaceEndsTheCallAndReportsItOnce() async {
        let core = core()
        defer { core.stop() }
        var events: [String] = []
        final class Transport: SkipVoiceTransport {
            var onEvent: (([String: Any]) -> Void)?
            var onDisconnect: (() -> Void)?
            let note: (String) -> Void
            init(note: @escaping (String) -> Void) { self.note = note }
            func makeOffer() async throws -> String { "offer" }
            func accept(answer: String) async throws {}
            func send(_ event: [String: Any]) -> Bool { true }
            func tearDown() { note("tear down") }
        }
        let services = SkipCallServices(
            state: { SkipVoiceState(available: true) },
            start: { _ in SkipVoiceCall(sdp: "answer", sessionId: "rtc_1") },
            report: { params in
                events.append("report \(params.sessionId)")
                return SkipVoiceUsage(reported: true)
            },
            transport: { Transport(note: { events.append($0) }) },
            microphone: { true }
        )
        let defaults = UserDefaults(suiteName: "skip-panel-\(UUID().uuidString)")!
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path), defaults: defaults, call: services)
        let first = Task { await model.run(identity: "site|me|ws") }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        await model.call.start()
        XCTAssertEqual(model.call.phase, .live)
        first.cancel()

        let second = Task { await model.run(identity: "site|me|other-ws") }
        defer { second.cancel() }
        let ended = await eventually { model.call.phase == .idle }
        XCTAssertTrue(ended)
        XCTAssertEqual(events, ["tear down", "report rtc_1"])
        XCTAssertEqual(model.call.error, SkipVoiceCopy.identityChanged)
    }
}

private final class Recorder: @unchecked Sendable {
    private let lock = NSLock()
    private var recorded: [String] = []
    var values: [String] { lock.withLock { recorded } }
    func add(_ value: String) { lock.withLock { recorded.append(value) } }
}

private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    func next() -> Int {
        lock.lock()
        defer { lock.unlock() }
        count += 1
        return count
    }
}
