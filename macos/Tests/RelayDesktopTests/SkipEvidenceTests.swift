import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// Home's questions carry the session index's evidence; citations become
/// links; a failed local answer shows the index's own list.
/// `gtk/src/models/skip_panel/tests.rs` covers GTK the same way.
@MainActor
final class SkipEvidenceTests: XCTestCase {
    private let available: [String: Any] = ["enabled": true, "enabled_by_environment": false,
        "available": true, "backend": "local_provider", "provider": "codex"]
    private let evidence: [String: Any] = [
        "text": "Agent Relay's session index for Today.\n[S1] Fix login (codex)\n  Outcome: Merged the fix.",
        "references": [["handle": "S1", "key": "codex:one", "title": "Fix login"]],
        "matched": 1, "detailed": 1, "listed": 0,
        "fallback": "**Today: 1 session active**\n- [S1] (not running): Merged the fix.",
        "build_ms": 3,
    ]

    private func started(_ core: FakeCore, loadedRows: Bool = true) async -> (SkipPanelModel, Task<Void, Never>) {
        let model = SkipPanelModel(client: CoreClient(socketPath: core.path))
        let running = Task { await model.run(identity: "me|workspace") }
        _ = await eventually { model.isEnabled }
        let rows = LocalSessionRow.merge(uploads: [
            UploadSession(included: false, isAgent: false, sessionId: "one", source: "codex", status: .notShared, title: "Fix login"),
            UploadSession(included: false, isAgent: false, sessionId: "secret", source: "codex", status: .notShared, title: "Hidden work"),
        ], sessions: [])
        model.readSessionRows = { loadedRows && $0 == "me|workspace" ? rows : [] }
        model.show(model.visiblePage(owner: "me|workspace"))
        return (model, running)
    }

    func testAHomeQuestionSendsTheIndexEvidenceAndKeepsItsHandles() async {
        let core = FakeCore()
        defer { core.stop() }
        let (available, evidence) = (available, evidence)
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.evidence") { _ in evidence }
        core.on("skip_panel.ask") { _ in ["message": "Merged the login fix [S1].", "suggestions": [], "actions": []] }
        let (model, running) = await started(core, loadedRows: false)
        defer { running.cancel() }
        model.draft = "What did the agents get done today?"
        await model.sendLocal(hidden: ["codex:secret"])

        let asked = core.lastParams("skip_panel.ask")?["page"] as? [String: Any]
        XCTAssertEqual(asked?["text"] as? String, evidence["text"] as? String, "the index replaces the bare session list")
        let params = core.lastParams("skip_panel.evidence") ?? [:]
        XCTAssertEqual(params["period"] as? String, "Today")
        XCTAssertEqual(params["hidden"] as? [String], ["codex:secret"])
        let titles = (params["titles"] as? [[String: Any]])?.compactMap { $0["key"] as? String }
        XCTAssertEqual(titles, [], "the index is still queried before any Home rows have loaded")
        let since = (params["since_ms"] as? NSNumber)?.doubleValue ?? 0
        XCTAssertEqual(since, Calendar.current.startOfDay(for: Date()).timeIntervalSince1970 * 1000, accuracy: 1)
        XCTAssertNil(params["keys"], "no scope narrows the sessions")
        XCTAssertEqual(model.thread?.references["S1"]?.key, "codex:one")
        XCTAssertEqual(model.thread?.turns.last?.content, "Merged the login fix [S1].")

        // A later question gives the core the handles already used.
        model.draft = "And which one is running?"
        await model.sendLocal(hidden: ["codex:secret"])
        let handles = core.lastParams("skip_panel.evidence")?["handles"] as? [[String: Any]]
        XCTAssertEqual(handles?.first?["handle"] as? String, "S1")
        XCTAssertEqual(handles?.first?["key"] as? String, "codex:one")
    }

    func testAFailedLocalAnswerShowsTheIndexList() async {
        let core = FakeCore()
        defer { core.stop() }
        let (available, evidence) = (available, evidence)
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.evidence") { _ in evidence }
        core.on("skip_panel.ask") { _ in throw FakeCore.Failure(kind: "refused", message: "Sign in to Codex.") }
        let (model, running) = await started(core)
        defer { running.cancel() }
        model.draft = "What got done?"
        await model.sendLocal()
        let answer = model.thread?.turns.last?.content ?? ""
        XCTAssertTrue(answer.hasPrefix("Codex couldn't answer (Sign in to Codex.), so here is what the session evidence shows."), answer)
        XCTAssertTrue(answer.hasSuffix("- [S1] (not running): Merged the fix."))
        XCTAssertEqual(model.thread?.turns.count, 2, "the question stays, answered by the index")
        XCTAssertEqual(model.draft, "")
    }

    func testWithoutAnIndexTheQuestionCarriesTheLoadedSessionsAndTheCoverageGap() async {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.ask") { _ in ["message": "Fix login is done.", "suggestions": [], "actions": []] }
        let (model, running) = await started(core)
        defer { running.cancel() }
        model.draft = "What got done?"
        await model.sendLocal(hidden: ["codex:secret"])
        let asked = core.lastParams("skip_panel.ask")?["page"] as? [String: Any]
        let context = asked?["text"] as? String ?? ""
        XCTAssertTrue(context.contains("Session index and workspace history could not be read."))
        XCTAssertTrue(context.contains("Fix login"))
        XCTAssertFalse(context.contains("Hidden work"))
        XCTAssertFalse(context.contains("Sessions on this computer"))
        XCTAssertEqual(core.callCount("skip_panel.evidence"), 0)
    }

    func testFollowUpTimesOutAndClosesTheProviderConnectionWhenEvidenceFails() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let available = available
        core.on("skip_panel.state") { _ in available }
        core.on("skip_panel.evidence") { _ in throw FakeCore.Failure(kind: "not_connected", message: "No index") }
        core.on("skip_panel.ask_stream") { _ in ["id": "question"] }
        let reads = Locked(0)
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_read") { _ in
            reads.value += 1
            if reads.value == 1 {
                return ["seq": 1, "text": "First answer", "answer": ["message": "First answer", "suggestions": [], "actions": []]]
            }
            release.wait()
            return ["seq": 0, "text": "", "answer": NSNull()]
        }
        let (model, running) = await started(core)
        defer { running.cancel() }
        model.draft = "What got done?"
        await model.sendLocal(hidden: ["codex:secret"])
        XCTAssertEqual(model.thread?.turns.last?.content, "First answer")
        let titles = (core.lastParams("skip_panel.evidence")?["titles"] as? [[String: String]])?.map { $0["key"] }
        XCTAssertEqual(titles, ["codex:one"])
        model.firstAnswerTimeout = .milliseconds(500)
        model.draft = "What can you tell me once sessions are listed?"
        let followUp = Task { await model.sendLocal() }
        let started = await eventually { core.callCount("skip_panel.ask_read") == 2 }
        XCTAssertTrue(started)
        XCTAssertTrue(model.isAsking)
        XCTAssertNotNil(model.thread?.askedAt)
        let id = try XCTUnwrap(core.connectionIDs("skip_panel.ask_read").last)
        await followUp.value
        XCTAssertFalse(model.isAsking)
        XCTAssertTrue(model.canSendLocal)
        XCTAssertEqual(model.thread?.turns.count, 2)
        XCTAssertEqual(model.thread?.error, "Codex took too long to start answering. Try again.")
        XCTAssertEqual(model.draft, "What can you tell me once sessions are listed?")
        release.signal()
        let closed = await eventually { core.connectionClosed(id) }
        XCTAssertTrue(closed)
    }

    func testTheChosenPeriodAndScopesNarrowTheRequest() throws {
        var calendar = Calendar(identifier: .iso8601)
        calendar.timeZone = .current
        let now = Date()
        let week = SkipEvidenceRequest.period([OrchestratorScope(kind: "Time", title: "This week", reference: "[Time: This week]")], now: now)
        XCTAssertEqual(week.label, "This week")
        XCTAssertEqual(week.since, calendar.dateInterval(of: .weekOfYear, for: now)?.start)
        XCTAssertEqual(SkipEvidenceRequest.period([], now: now).label, "Today")
        let session = OrchestratorScope(kind: "Session", title: "Fix login", reference: "[Session: Fix login; source: codex; id: one]")
        XCTAssertEqual(SkipEvidenceRequest.keys([session], captured: [session.id: ["codex:one"]], topics: nil), ["codex:one"])
        XCTAssertNil(SkipEvidenceRequest.keys([OrchestratorScope(kind: "Time", title: "Today", reference: "[Time: Today]")], captured: [:], topics: nil))
    }

    func testAPersonOrAgentChipNarrowsToItsOwnSessions() {
        for kind in ["Person", "Agent"] {
            let scope = OrchestratorScope(kind: kind, title: "Reviewer", reference: "[\(kind): @reviewer]")
            XCTAssertEqual(SkipEvidenceRequest.keys([scope], captured: [scope.id: ["codex:two", "codex:one"]], topics: nil),
                           ["codex:one", "codex:two"])
            XCTAssertEqual(SkipEvidenceRequest.keys([scope], captured: [scope.id: []], topics: nil), [])
            XCTAssertEqual(SkipEvidenceRequest.keys([scope], captured: [:], topics: nil), [])
        }
    }

    func testHidingAnUnrelatedSessionKeepsTheChosenScopes() {
        let week = OrchestratorScope(kind: "Time", title: "This week", reference: "[Time: This week]")
        let agent = OrchestratorScope(kind: "Agent", title: "Reviewer", reference: "[Agent: @reviewer]")
        let captured: [String: Set<String>] = [week.id: [], agent.id: ["codex:one"]]
        XCTAssertTrue(SkipEvidenceRequest.applies(week, captured: captured, hidden: ["codex:noisy"]))
        XCTAssertTrue(SkipEvidenceRequest.applies(agent, captured: captured, hidden: ["codex:noisy"]))
        XCTAssertFalse(SkipEvidenceRequest.applies(agent, captured: captured, hidden: ["codex:one"]))
    }

    func testCitationsBecomeLinksThatNameTheirSession() throws {
        let one = try JSONDecoder().decode(SkipEvidenceReference.self, from: Data(#"{"handle":"S1","key":"codex:one","title":"Fix [login]"}"#.utf8))
        let two = try JSONDecoder().decode(SkipEvidenceReference.self, from: Data(#"{"handle":"S2","key":"claude:two","title":"Docs"}"#.utf8))
        let linked = SkipCitations.linked("Done: [S1, S2]. Unknown [S9]. Code `[S1]`. Link [x](https://a.b)",
                                          references: ["S1": one, "S2": two])
        XCTAssertEqual(linked, "Done: [Fix (login)](agentrelay-skip://session?key=codex:one), [Docs](agentrelay-skip://session?key=claude:two). Unknown [S9]. Code `[S1]`. Link [x](https://a.b)")
        XCTAssertEqual(SkipCitations.key(SkipCitations.url("codex:one")), "codex:one")
        XCTAssertNil(SkipCitations.key(URL(string: "https://example.com/session?key=codex:one")!))
        // The rendered answer opens the link, not the raw handle.
        let attributed = try AttributedString(markdown: linked)
        let links = attributed.runs.compactMap(\.link).compactMap(SkipCitations.key)
        XCTAssertEqual(links, ["codex:one", "claude:two"])
    }
}
