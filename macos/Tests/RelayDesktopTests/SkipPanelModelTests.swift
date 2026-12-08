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
            let message = params["question"] is String ? "It waits on CI." : "Summary \(summaries.next())"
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
        model.connectionChanged()
        XCTAssertEqual(model.thread?.summary, "Summary 1", "the conversation is kept")
        XCTAssertEqual(model.thread?.turns.map(\.content), [], "the unanswered question is taken back")
        XCTAssertEqual(model.draft, "Why?")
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
