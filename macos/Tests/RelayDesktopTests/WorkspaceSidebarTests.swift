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
            agent("a", address: "a@ada-mac-mini-desktop"),
            agent("b", address: "b@ada-mac-mini-229221621257396224"),
            agent("c", address: nil, host: "Ada-Mac-Mini"),
            agent("d", address: "d@cloud-246859805091516416"),
            agent("e", address: "e@lab-mini-desktop"),
            agent("h", address: "h@ada-mac-mini-desktop-8735"),
            agent("f", address: "f@build-macbook-pro-254860309853634560"),
            agent("g", address: nil),
            agent("mine", address: "mine@here", where: .thisComputer),
        ]
        let machines = WorkspaceMachine.list(computerName: "Agent’s MacBook Pro",
                                             hostNames: ["Build-MacBook-Pro"], localSessions: 202, roster: roster)
        XCTAssertEqual(machines.map(\.name), ["Agent’s MacBook Pro", "Ada Mac Mini", "Another computer", "Cloud", "lab-mini"])
        XCTAssertEqual(machines.map(\.count), [202, 4, 1, 1, 1])
        XCTAssertEqual(machines.first { $0.name == "Cloud" }?.kind, .cloud)
        let ada = machines.first { $0.name == "Ada Mac Mini" }!
        XCTAssertEqual(ada.agents(in: roster).map(\.name), ["a", "b", "c", "h"])
    }

    func testCloudServersAreOneRowListedServerByServer() {
        let roster = [
            agent("lead", address: "lead@ip-192-0-2-8-desktop"),
            agent("worker", address: "worker@ip-192-0-2-22-100000000000000001"),
            agent("helper", address: "helper@ip-192-0-2-8-100000000000000002"),
            agent("named", address: nil, host: "ip-192-0-2-4.ec2.internal"),
            agent("ada", address: "ada@ada-mac-mini-desktop"),
            agent("skip", address: "skip@cloud-100000000000000003"),
        ]
        let machines = WorkspaceMachine.list(computerName: "Agent’s MacBook Pro", localSessions: 3, roster: roster)
        XCTAssertEqual(machines.map(\.name), ["Agent’s MacBook Pro", "ada-mac-mini", "Cloud", "Cloud servers"])
        let servers = try! XCTUnwrap(machines.first { $0.kind == .servers })
        XCTAssertEqual(servers.id, WorkspaceMachine.cloudServersID)
        XCTAssertEqual(servers.count, 4)
        let groups = servers.agentGroups(in: roster)
        XCTAssertEqual(groups.map(\.title), ["Server 192.0.2.4", "Server 192.0.2.8", "Server 192.0.2.22"])
        XCTAssertEqual(groups.map { $0.agents.map(\.name) }, [["named"], ["helper", "lead"], ["worker"]])
        XCTAssertEqual(servers.agents(in: roster).count, 4)
        XCTAssertNil(WorkspaceMachine.serverAddress("ip-192-0-2-999"))
        XCTAssertNil(WorkspaceMachine.serverAddress("ipad-mini"))
        XCTAssertEqual(WorkspaceMachine.serverAddress("IP-192-0-2-4"), "192.0.2.4")
    }

    func testMachineKeysIgnoreCaseIdsAndDesktopSuffixes() {
        XCTAssertEqual(WorkspaceMachine.key("Ada-Mac-Mini"), "adamacmini")
        XCTAssertEqual(WorkspaceMachine.key("ada-mac-mini-desktop"), "adamacmini")
        XCTAssertEqual(WorkspaceMachine.key("bobs-macbook-pro-desktop-8735"), "bobsmacbookpro")
        XCTAssertEqual(WorkspaceMachine.key("Bobs MacBook Pro"), "bobsmacbookpro")
        XCTAssertEqual(WorkspaceMachine.key("Studio.local"), "studio")
        XCTAssertEqual(WorkspaceMachine.key("box-10-0-0-4"), "box10004")
        XCTAssertEqual(WorkspaceMachine.addressHost("x@box-10-0-0-27-desktop"), "box-10-0-0-27-desktop")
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
