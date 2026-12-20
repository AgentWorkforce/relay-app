import Foundation
import XCTest
@testable import AgentRelayiPad

final class TaskTreeTests: XCTestCase {
    private let workspace = "00000000-0000-4000-8000-000000000002"
    private let now = ISO8601DateFormatter().date(from: "2026-12-20T18:00:00Z")!

    private func page(_ number: Int) throws -> Data {
        let name = number == 1 ? "page-one" : "page-two"
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: name, withExtension: "json", subdirectory: "task-tree"))
        return try Data(contentsOf: url)
    }

    private func changedPage(_ number: Int, _ change: (inout JSONObject) -> Void) throws -> Data {
        var raw = try XCTUnwrap(JSONSerialization.jsonObject(with: page(number)) as? JSONObject)
        change(&raw)
        return try JSONSerialization.data(withJSONObject: raw)
    }

    private func tree() async throws -> TaskTreeAnswer {
        let one = try page(1), two = try page(2)
        var cursors: [String?] = []
        let result = await TaskTreeReader.read(workspaceID: workspace) { cursor in
            cursors.append(cursor)
            return cursor == nil ? one : two
        }
        XCTAssertEqual(cursors.count, 2)
        XCTAssertNil(cursors[0])
        XCTAssertEqual(cursors[1], "synthetic-continuation")
        XCTAssertEqual(result.outcome, .ok)
        return result
    }

    func testFrozenPagesByAgentMatchDesktopOutline() async throws {
        let groups = TaskTreeOutline.groups(try await tree(), by: .byAgent, now: now)
        XCTAssertEqual(groups.map(\.heading.title), ["relay-madre", "kjgrok", "No orchestrator", "Done"])
        let madre = groups[0]
        XCTAssertEqual(madre.heading.kind, .manager(online: true))
        XCTAssertEqual(madre.heading.trailing, "1m")
        XCTAssertEqual(madre.rows.map(\.title), ["Guidance no-hold sync", "Remove repo docs", "Review the docs removal", "Issue audit"])
        XCTAssertEqual(madre.rows.map(\.depth), [1, 1, 2, 1])
        XCTAssertEqual(madre.rows.map(\.detail), ["guidance-sync", "docs-remover", "docs-reviewer", "Unassigned"])
        XCTAssertEqual(madre.rows[0].agentEndpoint, "guidance-sync@desk", "raw wire addresses are lifted just as Desktop does")
        XCTAssertEqual(madre.rows[2].agentEndpoint, "docs-reviewer@desk")
        XCTAssertEqual(madre.rows[0].accessory, .working)
        XCTAssertEqual(madre.rows[1].accessory, .pullRequest(url: "https://github.com/AgentWorkforce/relay/pull/2500", tint: .passing))
        XCTAssertEqual(madre.rows[2].accessory, .waiting(elapsed: "10m"))
        XCTAssertTrue(madre.rows[2].dimmed)
        XCTAssertEqual(madre.rows[3].accessory, .attention(elapsed: "1d"))
        XCTAssertEqual(groups[1].heading.kind, .manager(online: false))
        XCTAssertFalse(groups[0].collapsedByDefault)
        XCTAssertTrue(groups[3].collapsedByDefault)
        XCTAssertEqual(groups[3].rows.first?.accessory,
                       .pullRequest(url: "https://github.com/AgentWorkforce/relay/pull/2490", tint: .merged))
    }

    func testFrozenPagesByTaskMatchDesktopOutline() async throws {
        let groups = TaskTreeOutline.groups(try await tree(), by: .byTask, now: now)
        XCTAssertEqual(groups.map(\.heading.title), ["Guidance no-hold sync", "Remove repo docs", "Issue audit", "PR triage", "PR reviewer", "Done"])
        XCTAssertEqual(groups[1].heading.detail, "Orchestrator: relay-madre")
        XCTAssertEqual(groups[1].rows.map(\.kind), [.agent, .agent])
        XCTAssertEqual(groups[1].rows.map(\.title), ["docs-remover", "docs-reviewer"])
        XCTAssertEqual(groups[1].rows.map(\.detail), [nil, "Review the docs removal"])
        XCTAssertEqual(groups[1].rows.map(\.depth), [1, 1])
        XCTAssertNil(groups[1].rows[0].accessory)
        XCTAssertEqual(groups[2].rows.first?.title, "Unassigned")
        XCTAssertTrue(groups[2].rows.first?.dimmed ?? false)
        XCTAssertNil(groups[4].heading.detail)
    }

    private func assertUnavailable(_ tree: TaskTreeAnswer, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(tree.outcome, .unavailable, file: file, line: line)
        XCTAssertNotNil(tree.reason, file: file, line: line)
        XCTAssertTrue(tree.managers.isEmpty && tree.unmanaged.isEmpty && tree.settled.isEmpty, file: file, line: line)
        XCTAssertTrue(TaskTreeOutline.isEmpty(tree), file: file, line: line)
    }

    func testUnknownVersionOnSecondPageDiscardsFirstPage() async throws {
        let one = try page(1)
        let bad = try changedPage(2) { $0["contract"] = "relay-tasks-tree/999" }
        let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : bad }
        assertUnavailable(result)
    }

    func testMalformedNodeOnSecondPageDiscardsFirstPage() async throws {
        let one = try page(1)
        for key in ["id", "title", "status", "children"] {
            let bad = try changedPage(2) { raw in
                var rows = raw["unmanaged"] as! [JSONObject]
                rows[0].removeValue(forKey: key)
                raw["unmanaged"] = rows
            }
            let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : bad }
            assertUnavailable(result)
        }
    }

    func testMalformedNestedNodeIsNotSilentlyDropped() async throws {
        let bad = try changedPage(1) { raw in
            var managers = raw["managers"] as! [JSONObject]
            var tasks = managers[0]["tasks"] as! [JSONObject]
            tasks[1]["children"] = [["id": "broken-child", "title": 42]]
            managers[0]["tasks"] = tasks
            raw["managers"] = managers
        }
        let result = await TaskTreeReader.read(workspaceID: workspace) { _ in bad }
        assertUnavailable(result)
    }

    func testRequesterHintsNeverCreateLineageOrHiddenPlaceholders() async throws {
        let one = try page(1)
        let two = try changedPage(2) { raw in
            var rows = raw["unmanaged"] as! [JSONObject]
            rows[0]["requester"] = ["agent_name": "hidden-lead", "verified": true]
            rows[0]["requested_by"] = "hidden-lead"
            raw["unmanaged"] = rows
        }
        let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : two }
        let groups = TaskTreeOutline.groups(result, by: .byAgent, now: now)
        XCTAssertEqual(groups.map(\.heading.title), ["relay-madre", "kjgrok", "No orchestrator", "Done"])
        XCTAssertEqual(groups[2].rows.map(\.title), ["PR reviewer"])
        XCTAssertNil(result.unmanaged[0].reportsTo)
        XCTAssertFalse(groups.flatMap { [$0.heading] + $0.rows }.contains { $0.title.contains("hidden-lead") })
    }

    func testRefusalOnLaterPageDiscardsEarlierRows() async throws {
        let one = try page(1)
        let result = await TaskTreeReader.read(workspaceID: workspace) { cursor in
            if cursor == nil { return one }
            throw RelayAPIError(message: "Private", status: 403)
        }
        XCTAssertEqual(result.outcome, .denied)
        XCTAssertTrue(TaskTreeOutline.isEmpty(result))
    }

    func testMissingRouteIsUnavailable() async {
        let result = await TaskTreeReader.read(workspaceID: workspace) { _ in
            throw RelayAPIError(message: "Missing", status: 404)
        }
        assertUnavailable(result)
    }

    func testStaleCursorRestartsOnceAndDropsPriorPages() async throws {
        let one = try page(1), two = try page(2)
        var requests = 0
        let result = await TaskTreeReader.read(workspaceID: workspace) { _ in
            requests += 1
            if requests == 2 { throw RelayAPIError(message: "Stale", status: 409) }
            return requests == 4 ? two : one
        }
        XCTAssertEqual(requests, 4)
        XCTAssertEqual(result.outcome, .ok)
        XCTAssertEqual(result.managers.count, 2)
    }

    func testRepeatedStaleCursorFailsClosed() async throws {
        let one = try page(1)
        var requests = 0
        let result = await TaskTreeReader.read(workspaceID: workspace) { cursor in
            requests += 1
            if cursor != nil { throw RelayAPIError(message: "Stale", status: 409) }
            return one
        }
        XCTAssertEqual(requests, 4)
        assertUnavailable(result)
    }

    func testSnapshotMismatchAndCursorCycleFailClosed() async throws {
        let one = try page(1)
        let mismatch = try changedPage(2) { $0["as_of"] = "2026-12-21T18:00:00Z" }
        let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : mismatch }
        assertUnavailable(result)
        let repeated = await TaskTreeReader.read(workspaceID: workspace) { _ in one }
        assertUnavailable(repeated)
    }

    func testWrongWorkspaceAndUnknownVisibilityFailClosed() async throws {
        let one = try page(1)
        for (key, value) in [("workspace_id", "00000000-0000-4000-8000-000000000099"), ("visibility", "unknown")] {
            let two = try changedPage(2) { $0[key] = value }
            let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : two }
            assertUnavailable(result)
        }
    }

    func testMalformedOptionalFieldFailsClosed() async throws {
        let one = try page(1)
        let bad = try changedPage(2) { raw in
            var rows = raw["unmanaged"] as! [JSONObject]
            rows[0]["owner_agent_name"] = 42
            raw["unmanaged"] = rows
        }
        let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : bad }
        assertUnavailable(result)
    }

    func testUnavailableVisibilityDoesNotUpgradeOnNextPage() async throws {
        let one = try changedPage(1) { $0["visibility"] = "unavailable" }, two = try page(2)
        let result = await TaskTreeReader.read(workspaceID: workspace) { $0 == nil ? one : two }
        XCTAssertEqual(result.outcome, .ok)
        XCTAssertEqual(result.visibility, "unavailable")
    }

    func testEmptyTreeAndElapsedAndPullRequestWordingMatchDesktop() {
        let empty = TaskTreeAnswer(managers: [TaskTreeManager(agentId: "a", agentName: "lead")], outcome: .ok, settled: [], unmanaged: [])
        XCTAssertTrue(TaskTreeOutline.isEmpty(empty))
        XCTAssertTrue(TaskTreeOutline.groups(empty, by: .byTask).isEmpty)
        XCTAssertEqual(TaskTreeOutline.compactElapsed(59_000), "now")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(22 * 60_000), "22m")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(3 * 3_600_000), "3h")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(86_400_000), "1d")
        XCTAssertEqual(TaskTreeOutline.compactElapsed(-5), "now")
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "merged", ci: "failing"), .merged)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "closed", ci: "passing"), .neutral)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "open", ci: "failing"), .failing)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: "draft", ci: nil), .passing)
        XCTAssertEqual(TaskTreeAccessory.tint(pr: nil, ci: "unknown"), .neutral)
    }

    func testRouteUsesPersonWorkspaceAndEncodesCursor() throws {
        let path = try TaskTreeReader.path(workspaceID: workspace, cursor: "a+&cursor=evil/#")
        let components = try XCTUnwrap(URLComponents(string: path))
        XCTAssertEqual(components.path, "/workspaces/\(workspace)/tasks/tree")
        XCTAssertEqual(components.queryItems?.count, 2)
        XCTAssertEqual(components.queryItems?.last?.value, "a+&cursor=evil/#")
        XCTAssertThrowsError(try TaskTreeReader.path(workspaceID: "../other", cursor: nil))
    }
}
