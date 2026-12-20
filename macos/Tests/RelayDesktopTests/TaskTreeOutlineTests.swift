import Foundation
@testable import RelayDesktop
import RelayDesktopCore
import XCTest

final class TaskTreeOutlineTests: XCTestCase {
    /// The two pinned pages in `shared/task-tree/`, merged as the core
    /// merges them (`desktop-core/src/task_tree.rs`).
    private func tree() throws -> TaskTreeAnswer {
        struct Page: Decodable {
            let managers: [TaskTreeManager]
            let unmanaged: [TaskTreeNode]
            let settled: [TaskTreeNode]
        }
        let shared = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("shared/task-tree")
        let pages = try ["page-one", "page-two"].map {
            try JSONDecoder().decode(Page.self, from: Data(contentsOf: shared.appendingPathComponent("\($0).json")))
        }
        return TaskTreeAnswer(managers: pages.flatMap(\.managers), outcome: .ok, settled: pages.flatMap(\.settled),
                              unmanaged: pages.flatMap(\.unmanaged), visibility: "checked")
    }

    private let now = ISO8601DateFormatter().date(from: "2026-12-20T18:00:00Z")!

    func testByAgentListsEachOrchestratorWithItsTasksThenUnmanagedThenDone() throws {
        let groups = TaskTreeOutline.groups(try tree(), by: .byAgent, now: now)
        XCTAssertEqual(groups.map(\.heading.title), ["relay-madre", "kjgrok", "No orchestrator", "Done"])
        let madre = groups[0]
        XCTAssertEqual(madre.heading.kind, .manager(online: true))
        XCTAssertEqual(madre.heading.trailing, "1m", "the newest change among its tasks, children included")
        XCTAssertEqual(madre.rows.map(\.title), ["Guidance no-hold sync", "Remove repo docs", "Review the docs removal", "Issue audit"])
        XCTAssertEqual(madre.rows.map(\.depth), [1, 1, 2, 1])
        XCTAssertEqual(madre.rows.map(\.detail), ["guidance-sync", "docs-remover", "docs-reviewer", "Unassigned"])
        XCTAssertEqual(madre.rows[0].accessory, .working)
        // Raw pages keep the address under `agentRef`, which the core lifts
        // to `owner_address`; without it the name reaches the agent.
        XCTAssertEqual(madre.rows[0].agentEndpoint, "guidance-sync")
        XCTAssertEqual(madre.rows[1].accessory, .pullRequest(url: "https://github.com/AgentWorkforce/relay/pull/2500", tint: .passing))
        XCTAssertEqual(madre.rows[2].accessory, .waiting(elapsed: "10m"))
        XCTAssertTrue(madre.rows[2].dimmed)
        XCTAssertEqual(madre.rows[3].accessory, .attention(elapsed: "1d"))
        XCTAssertEqual(groups[1].heading.kind, .manager(online: false))
        XCTAssertFalse(groups[0].collapsedByDefault)
        XCTAssertTrue(groups[3].collapsedByDefault, "done work starts folded")
        XCTAssertEqual(groups[3].rows.first?.accessory,
                       .pullRequest(url: "https://github.com/AgentWorkforce/relay/pull/2490", tint: .merged))
    }

    func testByTaskListsEachTaskWithTheAgentsWorkingIt() throws {
        let groups = TaskTreeOutline.groups(try tree(), by: .byTask, now: now)
        XCTAssertEqual(groups.map(\.heading.title),
                       ["Guidance no-hold sync", "Remove repo docs", "Issue audit", "PR triage", "PR reviewer", "Done"])
        let docs = groups[1]
        XCTAssertEqual(docs.heading.detail, "Orchestrator: relay-madre")
        XCTAssertEqual(docs.rows.map(\.kind), [.agent, .agent])
        XCTAssertEqual(docs.rows.map(\.title), ["docs-remover", "docs-reviewer"])
        XCTAssertEqual(docs.rows.map(\.detail), [nil, "Review the docs removal"])
        XCTAssertEqual(docs.rows.map(\.depth), [1, 1])
        XCTAssertNil(docs.rows[0].accessory)
        XCTAssertEqual(groups[2].rows.first?.title, "Unassigned")
        XCTAssertTrue(groups[2].rows.first?.dimmed ?? false)
        XCTAssertNil(groups[4].heading.detail, "an unmanaged task has no orchestrator to name")
    }

    func testAnEmptyTreeIsEmpty() {
        let empty = TaskTreeAnswer(managers: [TaskTreeManager(agentId: "a", agentName: "lead")], outcome: .ok,
                                   settled: [], unmanaged: [])
        XCTAssertTrue(TaskTreeOutline.isEmpty(empty))
        XCTAssertEqual(TaskTreeOutline.groups(empty, by: .byTask).count, 0)
    }

    func testTheOwnersAddressIsMessagedWhenKnown() {
        let node = TaskTreeNode(id: "t", ownerAddress: "helper@desk", ownerAgentName: "helper", status: "in_progress", title: "T")
        let tree = TaskTreeAnswer(managers: [], outcome: .ok, settled: [], unmanaged: [node])
        XCTAssertEqual(TaskTreeOutline.groups(tree, by: .byAgent)[0].rows[0].agentEndpoint, "helper@desk")
    }

    func testCompactElapsed() {
        XCTAssertEqual(TaskTreeOutline.compactElapsed(59_000), "now")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(22 * 60_000), "22m")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(3 * 3_600_000), "3h")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(86_400_000), "1d")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(-5), "now")
    }

    func testPullRequestTints() {
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "merged", ci: "failing"), .merged)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "closed", ci: "passing"), .neutral)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "open", ci: "failing"), .failing)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "draft", ci: nil), .passing)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: nil, ci: "unknown"), .neutral)
    }

    func testGuidesContinueOnlyWhileALaterSiblingFollows() throws {
        let rows = TaskTreeOutline.groups(try tree(), by: .byAgent, now: now)[0].rows
        // Guidance (1), Remove repo docs (1), its child (2), Issue audit (1).
        XCTAssertEqual(AgentTasksPage.guides(rows, at: 0), [true])
        XCTAssertEqual(AgentTasksPage.guides(rows, at: 2), [true, false])
        XCTAssertEqual(AgentTasksPage.guides(rows, at: 3), [false])
    }
}
