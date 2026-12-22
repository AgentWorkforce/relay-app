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
    func testHomeQuestionsFollowTheConversation() {
        let starters = HomeCopy.questions(empty: true, followUps: [])
        XCTAssertEqual(starters.map(\.label), [
            "What did my agents finish today?",
            "What did the agents get done this week?",
            "Where are agents stuck right now?",
            "Which agents ran into each other?",
            "What's running on my other machines?",
        ])
        // Skip has no cost data, so spend is not offered.
        XCTAssertFalse(starters.contains { $0.label.localizedCaseInsensitiveContains("cost") })
        // The other machines row keeps its careful question and its context.
        XCTAssertEqual(starters.filter(\.otherMachines).map(\.prompt), [HomeCopy.otherMachinesPrompt])
        XCTAssertEqual(starters.filter { !$0.otherMachines }.map(\.prompt), starters.filter { !$0.otherMachines }.map(\.label))
        XCTAssertEqual(HomeCopy.questions(empty: false, followUps: ["Which ones?"]).first?.prompt, "Which ones?")
        XCTAssertEqual(HomeCopy.questions(empty: false, followUps: []).map(\.label),
                       ["What needs me next?", "Where are agents stuck right now?"])
        XCTAssertEqual(HomeCopy.headingWords, ["agents", "sessions", "tasks", "overlaps", "team", "spend"])
        XCTAssertEqual("\(HomeCopy.headingLead) \(HomeCopy.headingWords[0])", HomeCopy.heading)
        XCTAssertEqual(AskContextKind.allCases.map(\.rawValue), ["Task", "Person", "Agent", "Session", "Time"])
    }

    private func core() -> FakeCore {
        let core = FakeCore()
        let summaries = Counter()
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false, "available": true, "backend": "local_provider", "provider": "codex"] }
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
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path), defaults: defaults)
        // The page-summary engine on its own; Home turns it off.
        model.summarizesPages = true
        return model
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
    /// An answer from before a core reconnect is dropped, the page's
    /// conversation stays, and an unanswered question goes back into the
    /// draft.
    func testAReconnectKeepsTheConversationAndReturnsAnUnansweredQuestion() async {
        let core = core()
        defer { core.stop() }
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary == "Summary 1" }
        XCTAssertTrue(summarized)
        core.on("skip_panel.ask") { _ in
            Thread.sleep(forTimeInterval: 1.5)
            return ["message": "Too late.", "suggestions": [String](), "actions": [[String: Any]]()]
        }
        let asking = Task { await model.ask("Why?") }
        let inFlight = await eventually { model.isAsking }
        XCTAssertTrue(inFlight)
        model.draft = "A message to Skip"
        model.connectionChanged()
        XCTAssertEqual(model.thread?.summary, "Summary 1", "the conversation is kept")
        XCTAssertEqual(model.thread?.turns.map(\.content), [], "the unanswered question is taken back")
        XCTAssertEqual(model.pageDraft, "Why?", "into the page's own composer")
        XCTAssertEqual(model.draft, "A message to Skip", "Home's direct-message draft is untouched")
        XCTAssertFalse(model.isAsking)
        await asking.value
        XCTAssertEqual(model.thread?.turns.map(\.content), [], "the late answer is dropped")
    }

    /// Ages move on while the sessions list stays the same: the page's basis,
    /// which decides whether it is summarized again, does not.
    func testAnIdleSessionsPageKeepsItsBasisAsTimePasses() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let upload = UploadSession(cwd: "/w/relay", included: true, isAgent: false,
                                   lastActivityMs: Int64((now.timeIntervalSince1970 - 300) * 1000),
                                   sessionId: "fix", source: "claude", status: .uploaded, title: "fix-ci")
        let rows = LocalSessionRow.merge(uploads: [upload], sessions: [])
        let first = SkipPageDescriber.sessions(rows, search: "", now: now)
        let later = SkipPageDescriber.sessions(rows, search: "", now: now.addingTimeInterval(600))
        XCTAssertNotEqual(first.text, later.text, "the ages moved on")
        XCTAssertEqual(first.basis, later.basis)
        XCTAssertTrue(first.text.contains("updated 5m ago"))
        XCTAssertEqual(SkipPanelModel.retryAfter(failures: 1), 30)
        XCTAssertEqual(SkipPanelModel.retryAfter(failures: 3), 120)
        XCTAssertEqual(SkipPanelModel.retryAfter(failures: 30), SkipPanelModel.staleAfter)
    }

    /// On Chat, a session chosen there is described as on Sessions with its
    /// reader's lines; otherwise the page in Linux's words.
    func testChatDescribesTheChosenSessionOrThePageAsLinuxDoes() {
        let upload = Fixture.uploadSession(source: "claude", sessionId: "fix", title: "fix-ci", status: .uploaded)
        let rows = LocalSessionRow.merge(uploads: [upload], sessions: [])
        let row = rows[0]
        let entry = LocalTranscriptEntry(id: "1", kind: "text", role: "assistant", text: "CI is green.",
                                         timestampMs: 1, truncated: false)
        let chosen = SkipPageDescriber.chatPage(selected: .local(row.id), rows: rows, transcript: (row.id, [entry]))
        XCTAssertEqual(chosen.key, "session|\(row.id)")
        XCTAssertTrue(chosen.text.contains("[assistant] CI is green."))
        let otherLines = SkipPageDescriber.chatPage(selected: .local(row.id), rows: rows, transcript: ("other", [entry]))
        XCTAssertTrue(otherLines.text.contains("No transcript lines are shown yet."))
        for fallback in [
            SkipPageDescriber.chatPage(selected: nil, rows: rows, transcript: nil),
            SkipPageDescriber.chatPage(selected: .elsewhere("skip@cloud"), rows: rows, transcript: nil),
            SkipPageDescriber.chatPage(selected: .local("gone"), rows: rows, transcript: nil),
        ] {
            XCTAssertEqual(fallback, SkipPageDescriber.chat)
        }
        // gtk/src/models/chat.rs CHAT_TITLE and CHAT_SUBTITLE, joined as
        // skip_plain_page joins them.
        XCTAssertEqual(SkipPageDescriber.chat.title, "Chat")
        XCTAssertEqual(SkipPageDescriber.chat.text, "Chat: Every agent on this computer.")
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
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        model.show(page)
        let summarized = await eventually(5) { model.thread?.summary != nil }
        XCTAssertTrue(summarized)
        // The local transport streams summaries too when offered. Arm the
        // question-only stream after the initial summary has completed.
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
        let reads = Counter()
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
        // The local transport streams summaries too when offered. Arm the
        // question-only stream after the initial summary has completed.
        core.on("skip_panel.ask_stream") { _ in ["id": "q\(reads.next())"] }
        // The first question's read fails; the second's never ends.
        core.on("skip_panel.ask_read") { params in
            if params["id"] as? String == "q1" {
                throw FakeCore.Failure(kind: "cloud_failed", message: "Skip could not answer.")
            }
            Thread.sleep(forTimeInterval: 0.05)
            return ["seq": 1, "text": "It is ", "tool": NSNull(), "answer": NSNull()]
        }

        let failed = try? await model.askSpoken("Why?") { _ in }
        XCTAssertNil(failed)
        guard let failedConnection = core.connectionIDs("skip_panel.ask_stream").first else {
            XCTFail("The failed question opened its own stream connection")
            return
        }
        let failedStopped = await eventually { core.connectionClosed(failedConnection) }
        XCTAssertTrue(failedStopped, "A failed read closes its owning connection")
        XCTAssertEqual(model.thread?.error, "Skip could not answer.")

        var partials: [String] = []
        let asking = Task { try await model.askSpoken("And now?") { partials.append($0) } }
        let started = await eventually { !partials.isEmpty }
        XCTAssertTrue(started)
        guard let cancelledConnection = core.connectionIDs("skip_panel.ask_stream").last else {
            asking.cancel()
            XCTFail("The pending question opened its own stream connection")
            return
        }
        XCTAssertNotEqual(cancelledConnection, failedConnection)
        asking.cancel()
        let result = await asking.result
        XCTAssertThrowsError(try result.get())
        let stopped = await eventually { core.connectionClosed(cancelledConnection) }
        XCTAssertTrue(stopped, "Cancellation closes the pending question's owning connection")
        XCTAssertEqual(model.thread?.turns.map(\.content), [], "nothing is added for it")
        XCTAssertEqual(model.thread?.asking, false)
        XCTAssertNil(model.thread?.error, "hanging up is not an error")
        XCTAssertEqual(performed, [], "no action runs after hanging up")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1, "Only the initial summary uses unary ask")
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 2, "No replay or fallback question")
        XCTAssertEqual(core.allParams("skip_panel.ask_stream").compactMap { $0["question"] as? String }, ["Why?", "And now?"])
        for method in ["skip_panel.ask_cancel", "skip_panel.voice_start", "skip_panel.voice_usage", "messages.send", "messages.history"] {
            XCTAssertEqual(core.callCount(method), 0, "Local question ownership has no hosted cancellation, voice or messaging fallback")
        }
    }

    func testASpokenAnswersNavigationRunsOnceThroughTheCheckedPath() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false, "available": true, "backend": "local_provider", "provider": "codex"] }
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
        XCTAssertEqual(model.threads[page.key]?.done, ["Orchestrator: Search sessions for “fix-ci”"])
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

    /// A core reconnect loses whatever the call was asking: the call ends
    /// and says so, rather than speaking the error as an answer and
    /// listening on.
    func testACoreReconnectEndsTheCallAndSaysSo() async {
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
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        let enabled = await eventually { model.isEnabled }
        XCTAssertTrue(enabled)
        await model.call.start()
        XCTAssertEqual(model.call.phase, .live)

        model.connectionChanged()
        let ended = await eventually { model.call.phase == .idle }
        XCTAssertTrue(ended)
        XCTAssertEqual(events, ["tear down", "report rtc_1"])
        XCTAssertEqual(model.call.error, SkipVoiceCopy.lost)
        // Without a call, a reconnect ends nothing.
        model.connectionChanged()
        XCTAssertEqual(events.count, 2)
    }

    /// A question spoken on a call is in flight when the connection drops:
    /// it is taken back from the page conversation, and never lands in
    /// Home's direct-message draft, where Send would make it a message.
    func testASpokenQuestionLostOnAReconnectNeverReachesTheMessageDraft() async {
        let core = core()
        defer { core.stop() }
        core.on("skip_panel.ask") { params in
            if params["question"] is String { Thread.sleep(forTimeInterval: 1.5) }
            return ["message": "Summary", "suggestions": [String](), "actions": [[String: Any]]()]
        }
        let model = model(core)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = ""
        let speaking = Task { try? await model.askSpoken("Who is stuck?") }
        let inFlight = await eventually { model.isAsking }
        XCTAssertTrue(inFlight)
        model.connectionChanged()
        XCTAssertEqual(model.draft, "", "call speech never becomes a direct message")
        XCTAssertEqual(model.thread?.turns.map(\.content) ?? [], [])
        _ = await speaking.value
        XCTAssertEqual(model.draft, "")
    }

    /// Home's model as the app makes it: a page shown is never summarized
    /// on its own, so Skip is asked nothing until the person speaks.
    func testHomeIsNotSummarizedOnItsOwn() async {
        let core = core()
        defer { core.stop() }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path),
                                   defaults: UserDefaults(suiteName: "skip-panel-\(UUID().uuidString)")!)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        try? await Task.sleep(for: SkipPanelModel.settle + .milliseconds(800))
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
        XCTAssertNil(model.thread?.summary)
    }

    /// What is said on a call joins the page conversation shown under the
    /// call strip, and never Home's direct messages with Skip.
    func testACallsTurnsStayOutOfTheDirectMessages() async {
        let core = core()
        defer { core.stop() }
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path),
                                   defaults: UserDefaults(suiteName: "skip-panel-\(UUID().uuidString)")!)
        let running = Task { await model.run(identity: "site|me|ws") }
        defer { running.cancel() }
        _ = await eventually { model.isEnabled }
        model.show(page)
        model.draft = "A message to Skip"
        let said = try? await model.askSpoken("Why is fix-ci stuck?")
        XCTAssertEqual(said, "It's waiting on CI.")
        XCTAssertEqual(model.thread?.turns.map(\.content), ["Why is fix-ci stuck?", "It's waiting on CI."])
        XCTAssertEqual(core.lastParams("skip_panel.ask")?["spoken"] as? Bool, true)
        XCTAssertEqual(model.draft, "A message to Skip", "the message draft is untouched")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 1, "one spoken question uses the local assistant")
        XCTAssertEqual(core.callCount("messages.send"), 0)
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
