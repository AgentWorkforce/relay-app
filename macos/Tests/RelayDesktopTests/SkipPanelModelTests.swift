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
