import XCTest
@testable import RelayDesktopCore

/// Running now (spec Part B §3.3): streams with a running session or one
/// waiting on you, waiting first, then the most agents.
final class RunningNowTests: XCTestCase {
    private func session(_ id: String, _ state: SkipWorkState, at: String? = nil) -> ProjectSession {
        ProjectSession(key: "codex:\(id)", lastActiveAt: at, reason: "", sessionId: id, source: "codex", state: state, title: "Title \(id)")
    }

    private func project(_ id: String, _ sessions: [ProjectSession]) -> Project {
        Project(id: id, lastActiveAt: "2026-12-04T08:00:00Z", name: "Task \(id)", repositories: [],
                sessions: sessions, state: .working, summary: "Summary \(id)")
    }

    func testStreamsWithWorkOrAWaitingSessionWaitingFirstThenMostAgents() {
        let report = ProjectsReport(
            briefing: SkipBriefing(headline: "", moving: [], ready: [], stuck: []),
            generatedAt: "2026-12-04T10:00:00Z",
            projects: [
                project("quiet", [session("1", .idle), session("2", .done)]),
                project("small", [session("3", .working)]),
                project("big", [session("4", .working, at: "2026-12-04T09:00:00Z"),
                                session("5", .done, at: "2026-12-04T09:30:00Z"),
                                session("6", .idle, at: "2026-12-04T08:00:00Z")]),
                project("asks", [session("7", .needsYou)]),
            ]
        )
        let streams = RunningStream.list(WorkTopic.list(report))
        XCTAssertEqual(streams.map(\.id), ["asks", "big", "small"])
        XCTAssertEqual(streams[0].waiting, 1)
        let big = streams[1]
        XCTAssertEqual(big.agents, 3)
        XCTAssertEqual(big.now, "Title 5", "what moved last")
        XCTAssertEqual(big.latest?.sessionId, "5")
        XCTAssertEqual(big.done, 1.0 / 3, accuracy: 0.001)
        XCTAssertEqual(big.help, "Task big: 3 agents, 33% done")
        XCTAssertEqual(streams[2].done, 0.12, "the pie always shows")
        XCTAssertEqual(streams[0].help, "Task asks: 1 agent, 0% done, 1 waiting on you")
        XCTAssertEqual(RunningNowCopy.badge(120), "99+")
        XCTAssertEqual(RunningNowCopy.open(1), "Open running now, 1 task running")
        XCTAssertEqual(RunningNowCopy.waiting(2), "2 wait on you")
    }

    func testThePanelWidthStaysBetween240And440() {
        XCTAssertEqual(RunningNowWidth.clamp(100), 240)
        XCTAssertEqual(RunningNowWidth.clamp(320), 320)
        XCTAssertEqual(RunningNowWidth.clamp(900), 440)
        XCTAssertEqual(RunningNowWidth.clamp(.nan), 288)
    }
}
