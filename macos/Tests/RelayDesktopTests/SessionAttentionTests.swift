import XCTest
import RelayDesktopCore
@testable import RelayDesktop

@MainActor
final class SessionAttentionTests: XCTestCase {
    func testStatusIsTheCoresReadingAndNothingElse() {
        func status(_ state: SessionActivityState, _ detail: String? = nil) -> SessionStatus {
            SessionStatus(reading: SessionLive(state: state, detail: detail))
        }
        XCTAssertEqual(status(.waitingForYou, "approve Bash").label, "Waiting for you")
        XCTAssertEqual(status(.waitingForYou).attention, .needsYou)
        XCTAssertEqual(status(.thinking).label, "Thinking")
        XCTAssertEqual(status(.tool, "Bash").label, "Running Bash")
        XCTAssertEqual(status(.tool).label, "Running a tool")
        XCTAssertEqual(status(.running).label, "Running")
        XCTAssertEqual([SessionActivityState.thinking, .tool, .running].map { status($0).attention }, [.working, .working, .working])
        XCTAssertEqual(status(.idle).label, "Idle")
        XCTAssertEqual(status(.idle).attention, .idle, "Running at its prompt is not working")
        XCTAssertEqual(status(.ended).label, "Finished")
        XCTAssertEqual(status(.ended).attention, .finished)
        // The core reports every session that has not ended.
        XCTAssertEqual(SessionStatus(reading: nil), status(.ended))
        // Until its readings arrive, and for a state this build does not know, nothing is claimed.
        let unread = SessionStatus(reading: nil, known: false)
        XCTAssertEqual(unread.label, SessionStatus.unread)
        XCTAssertEqual(unread.attention, .idle)
        XCTAssertEqual(status(.unknown), unread)
        // Archived is the thread's own fact, whatever the session does.
        let archived = SessionStatus(reading: SessionLive(state: .tool), archived: true, known: false)
        XCTAssertEqual(archived.label, "Archived")
        XCTAssertEqual(archived.attention, .finished)
        XCTAssertEqual(SessionAttention.allCases.sorted(), [.needsYou, .working, .idle, .finished])
    }

    func testIsActiveAndTheQuerysStatesFollowTheReading() {
        // `is:active`: a turn under way, waiting for the person, or running.
        XCTAssertEqual(SessionAttention.allCases.filter(\.isActive), [.needsYou, .working])
        let row = LocalSessionRow.merge(uploads: [], sessions: [Fixture.localSession(target: Target(id: "a", kind: .codex), title: "A", running: true)])[0]
        // The session list calls it active; the reading decides when there is one.
        XCTAssertTrue(LocalSessionQuery("is:active").matches(row))
        XCTAssertFalse(LocalSessionQuery("is:active").matches(row, active: false))
        XCTAssertTrue(LocalSessionQuery("is:inactive").matches(row, active: false))
        XCTAssertTrue(LocalSessionQuery("is:active").matches(row, active: true))
        XCTAssertFalse(LocalSessionQuery("is:inactive").matches(row, active: true))

        // What the core's query is sent: each session's state by its row's key.
        let codex = Target(id: "a", kind: .codex), grok = Target(id: "g", kind: .grok)
        let states = SessionLive.queryStates(
            live: [codex: SessionLive(state: .tool, detail: "exec"), grok: SessionLive(state: .idle)],
            byKey: ["antigravity:conv": SessionLive(state: .waitingForYou), "codex:a": SessionLive(state: .idle)],
            rowKeys: [codex: "codex:a"])
        XCTAssertEqual(states, ["codex:a": .tool, "antigravity:conv": .waitingForYou],
                       "A running session's own reading is its row's; one with no row is not sent")
    }

    func testLiveReadingsKeepOnlyWhatARowDrawsAndUnknownStatesDecode() throws {
        let json = #"{"sessions":[{"target":{"kind":"codex","id":"a"},"state":"tool","detail":" exec ","as_of_ms":5,"facts":{"model":"m","n":1},"lifecycle":{"archived":true,"branch":"main"}},{"target":{"kind":"grok","id":"b"},"state":"dancing"},{"target":{"kind":"claude-terminal","id":"c"},"state":"waiting_for_you"}]}"#
        let decoded = try JSONDecoder().decode(SessionActivities.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.sessions[0].lifecycle?.branch, "main")
        XCTAssertEqual(decoded.sessions[1].state, .unknown, "A state this build does not know is unknown, never a guess")
        let index = SessionLive.index(decoded.sessions)
        XCTAssertEqual(index[Target(id: "a", kind: .codex)], SessionLive(state: .tool, detail: "exec", archived: true))
        XCTAssertEqual(index[Target(id: "a", kind: .codex)]?.line, "Running exec")
        XCTAssertEqual(index[Target(id: "c", kind: .claudeTerminal)]?.line, "Waiting for you")
        XCTAssertEqual(SessionLive(state: .waitingForYou, detail: "approve Bash").line, "Waiting for you: approve Bash")
        XCTAssertEqual(SessionLive(state: .tool).line, "Running a tool")
        for state in [SessionActivityState.thinking, .running, .idle, .ended, .unknown] { XCTAssertNil(SessionLive(state: state, detail: "x").line) }
        // The time and the captured facts change without changing a row.
        let later = SessionLiveActivity(asOfMs: 9, detail: "exec", facts: .null, lifecycle: SessionLifecycle(archived: true), state: .tool, target: Target(id: "a", kind: .codex))
        XCTAssertEqual(SessionLive(later), index[Target(id: "a", kind: .codex)])
    }

    func testHistoryKeyedReadingsDecodeAndIndexByRowKey() throws {
        let json = #"{"sessions":[],"history":[{"source":"antigravity","session_id":"root:abc:conv","state":"tool","detail":" run_command ","as_of_ms":5,"facts":{"status":"CASCADE_RUN_STATUS_RUNNING","serving":true}},{"source":"cursor","session_id":"c1","state":"waiting_for_you","detail":"plan approval"},{"source":"cursor","session_id":"c2","state":"dancing"}]}"#
        let decoded = try JSONDecoder().decode(SessionActivities.self, from: Data(json.utf8))
        let index = SessionLive.historyIndex(decoded.history)
        XCTAssertEqual(index["antigravity:root:abc:conv"], SessionLive(state: .tool, detail: "run_command"))
        XCTAssertEqual(index["cursor:c1"]?.line, "Waiting for you: plan approval")
        XCTAssertEqual(index["cursor:c2"]?.state, .unknown)
        // A core from before history-keyed readings sends none.
        let earlier = try JSONDecoder().decode(SessionActivities.self, from: Data(#"{"sessions":[]}"#.utf8))
        XCTAssertNil(earlier.history)
        XCTAssertTrue(SessionLive.historyIndex(earlier.history).isEmpty)
        // What the core can report on, per harness.
        let coverage = try JSONDecoder().decode(SessionActivityCoverage.self, from: Data(#"{"sources":[{"source":"devin","keyed_by":[],"states":[],"signal":"none"},{"source":"cursor","keyed_by":["target","history"],"states":["thinking","tool","waiting_for_you","idle"],"signal":"x"}]}"#.utf8))
        XCTAssertTrue(coverage.sources[0].states.isEmpty)
        XCTAssertEqual(coverage.sources[1].keyedBy, ["target", "history"])
    }

    func testWorkIndexKeysSessionsByTheirFirstGroup() {
        func session(_ id: String, _ state: SkipWorkState, _ reason: String) -> ProjectSession {
            ProjectSession(key: "codex:" + id, reason: reason, sessionId: id, source: "codex", state: state, title: id)
        }
        let report = ProjectsReport(briefing: SkipBriefing(headline: "", moving: [], ready: [], stuck: []), generatedAt: "", projects: [
            Project(id: "1", name: "Burn-down", repositories: [], sessions: [session("a", .needsYou, " Approve the merge ")], state: .needsYou, summary: "Merging the backlog"),
            Project(id: "2", name: "Research", repositories: [], sessions: [session("a", .idle, "dup"), session("b", .working, "")], state: .working, summary: "")
        ])
        let index = SessionWorkIndex(report: report)
        XCTAssertEqual(index.work(for: "codex:a"), SessionWork(state: .needsYou, reason: "Approve the merge", group: "Burn-down"))
        XCTAssertEqual(index.work(for: "codex:b")?.group, "Research")
        XCTAssertEqual(index.groupSummaries, ["Burn-down": "Merging the backlog"])
        XCTAssertNil(index.work(for: "codex:c"))
        XCTAssertTrue(SessionWorkIndex(report: nil).isEmpty)
    }

    private func entries() -> [SessionSearchSnapshot.Entry] {
        func upload(_ id: String, _ ms: Int64) -> UploadSession {
            UploadSession(included: true, isAgent: false, lastActivityMs: ms, sessionId: id, source: "codex", status: .uploaded, title: id)
        }
        let rows = LocalSessionRow.merge(uploads: [upload("done", 400), upload("idle", 300), upload("busy", 200), upload("ask", 100), upload("busy2", 250)], sessions: [])
        let states: [String: (SessionAttention, String?)] = [
            "codex:done": (.finished, "Burn-down"), "codex:idle": (.idle, nil), "codex:busy": (.working, "Research"),
            "codex:ask": (.needsYou, "Burn-down"), "codex:busy2": (.working, "Research")]
        return rows.map {
            SessionSearchSnapshot.Entry(row: $0, uploadState: nil, status: nil, onRelay: nil, uploadEnabled: nil,
                                        attention: states[$0.id]!.0, workGroup: states[$0.id]!.1)
        }
    }

    func testAttentionSortSectionsAnUngroupedListAndLeadsWithTheLatest() {
        let result = SessionSearchSnapshot(entries: entries(), query: "", sort: LocalSessionSort(column: .attention)).results()
        XCTAssertEqual(result.rows.map(\.id), ["codex:ask", "codex:busy2", "codex:busy", "codex:idle", "codex:done"])
        XCTAssertEqual(result.groups.map(\.key), ["Needs you", "Working", "Idle", "Finished"])
        let plain = SessionSearchSnapshot(entries: entries(), query: "", sort: LocalSessionSort()).results()
        XCTAssertEqual(plain.groups.map(\.key), [""], "Any other order stays one unsectioned list")
    }

    func testWorkGroupsCarryCountsAndSummariesAndUngroupedComesLast() {
        var snapshot = SessionSearchSnapshot(entries: entries(), query: "", sort: LocalSessionSort(), grouping: .workGroup)
        snapshot.groupSummaries = ["Burn-down": "Merging the backlog"]
        let groups = snapshot.results().groups
        XCTAssertEqual(groups.map(\.key), ["Burn-down", "Research", SessionWorkIndex.ungrouped])
        XCTAssertEqual(groups[0].attention, [.needsYou: 1, .finished: 1])
        XCTAssertEqual(groups[0].summary, "Merging the backlog")
        XCTAssertNil(groups[1].summary)
        snapshot.showFinishedSessions = false
        XCTAssertEqual(snapshot.results().rows.map(\.id).sorted(), ["codex:ask", "codex:busy", "codex:busy2", "codex:idle"])
    }

    func testSavedViewsFromBeforeFinishedFilterShowFinished() throws {
        let old = #"{"search":"","grouping":"None","sort":{"column":"Updated","ascending":false},"columns":"","showHidden":false}"#
        let decoded = try JSONDecoder().decode(SessionViewConfiguration.self, from: Data(old.utf8))
        XCTAssertEqual(decoded, SessionViewConfiguration(search: "", grouping: .none, sort: LocalSessionSort(), columns: SessionColumnLayout(), showHidden: false, showFinished: true))
        XCTAssertNotEqual(decoded, SessionViewConfiguration(search: "", grouping: .none, sort: LocalSessionSort(), columns: SessionColumnLayout(), showHidden: false, showFinished: false))
    }
}
