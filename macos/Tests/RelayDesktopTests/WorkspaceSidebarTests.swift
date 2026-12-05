import XCTest
@testable import RelayDesktopCore

final class WorkspaceSidebarTests: XCTestCase {
    private func agent(_ name: String, address: String?, host: String? = nil,
                       where place: RosterWhere = .otherDesktop) -> RosterAgent {
        RosterAgent(address: address, description: "", host: host, isSelf: false, kind: "agent", liveness: .live,
                    name: name, status: "active", where: place)
    }

    func testOneMachineIsOneRowWhateverItsSpelling() {
        let roster = [
            agent("a", address: "a@studio-mac-mini-desktop"),
            agent("b", address: "b@studio-mac-mini-100000000000000001"),
            agent("c", address: nil, host: "Studio-Mac-Mini"),
            agent("d", address: "d@cloud-100000000000000002"),
            agent("e", address: "e@lab-mini-desktop"),
            agent("f", address: "f@example-macbook-pro-100000000000000003"),
            agent("g", address: nil),
            agent("mine", address: "mine@here", where: .thisComputer),
        ]
        let machines = WorkspaceMachine.list(computerName: "Example’s MacBook Pro",
                                             hostNames: ["Example-MacBook-Pro"], localSessions: 202, roster: roster)
        XCTAssertEqual(machines.map(\.name), ["Example’s MacBook Pro", "Another computer", "Cloud", "lab-mini", "Studio Mac Mini"])
        XCTAssertEqual(machines.map(\.count), [202, 1, 1, 1, 3])
        XCTAssertEqual(machines.first { $0.name == "Cloud" }?.kind, .cloud)
        let studio = machines.first { $0.name == "Studio Mac Mini" }!
        XCTAssertEqual(studio.agents(in: roster).map(\.name), ["a", "b", "c"])
    }

    func testMachineKeysIgnoreCaseIdsAndDesktopSuffixes() {
        XCTAssertEqual(WorkspaceMachine.key("Studio-Mac-Mini"), "studiomacmini")
        XCTAssertEqual(WorkspaceMachine.key("studio-mac-mini-desktop"), "studiomacmini")
        XCTAssertEqual(WorkspaceMachine.key("Workshop.local"), "workshop")
        XCTAssertEqual(WorkspaceMachine.key("build-7-12-3"), "build7123")
        XCTAssertEqual(WorkspaceMachine.addressHost("x@build-7-12-27-desktop"), "build-7-12-27-desktop")
        XCTAssertNil(WorkspaceMachine.addressHost("no-at-sign"))
    }

    func testTopicsPutWhatNeedsThePersonFirstThenTheNewest() {
        func session(_ id: String, _ source: String, _ state: SkipWorkState) -> ProjectSession {
            ProjectSession(key: id, reason: "", sessionId: id, source: source, state: state, title: id)
        }
        let report = ProjectsReport(
            briefing: SkipBriefing(headline: "", moving: [], ready: [], stuck: []),
            generatedAt: "2026-12-04T10:00:00Z",
            projects: [
                Project(id: "old", lastActiveAt: "2026-12-04T08:00:00Z", name: "Old", repositories: [],
                        sessions: [session("1", "codex", .working)], state: .working, summary: ""),
                Project(id: "new", lastActiveAt: "2026-12-04T09:59:00.500Z", name: "New", repositories: [],
                        sessions: [session("2", "claude", .idle)], state: .idle, summary: ""),
                Project(id: "stuck", lastActiveAt: "2026-12-03T08:00:00Z", name: "Stuck", repositories: [],
                        sessions: [session("3", "codex", .needsYou), session("4", "codex", .working),
                                   session("5", "claude", .needsYou)],
                        state: .needsYou, summary: ""),
            ]
        )
        let topics = WorkTopic.list(report)
        XCTAssertEqual(topics.map(\.id), ["stuck", "new", "old"])
        XCTAssertEqual(topics[0].needsYou, 2)
        XCTAssertEqual(topics[0].sources, ["codex", "claude"])
        XCTAssertEqual(topics[0].chatsText, "3 chats")
        XCTAssertNotNil(topics[1].updatedAt)
        let now = WorkTopic.date("2026-12-04T10:00:00Z")!
        XCTAssertEqual(WorkTopic.age(of: topics[2].updatedAt, now: now), "2h")
        XCTAssertEqual(WorkTopic.age(of: now.addingTimeInterval(-30), now: now), "now")
        XCTAssertEqual(WorkTopic.age(of: nil, now: now), "")
    }
}
