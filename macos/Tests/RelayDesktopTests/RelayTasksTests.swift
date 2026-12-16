import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

final class RelayTasksTests: XCTestCase {
    static func fixture() throws -> RelayTaskList {
        let json = """
        {"owned":[{"id":"task-owned","title":"Review the release checklist","notes":"Check the documented steps.","due_at":"2026-12-18T09:00:00Z","status":"in_progress","owner_kind":"agent","owner_agent_name":"example-worker","revision":2,"overdue":false,"due_today":true,"result_summary":"Checklist review underway."}],"unassigned":[{"id":"task-unscheduled","title":"Write the handoff notes","notes":"","status":"todo","revision":1,"overdue":false,"due_today":false},{"id":"task-overdue","title":"Verify the example workflow","notes":"Run the documented workflow.","due_at":"2026-12-15T12:00:00.000Z","status":"todo","revision":1,"overdue":true,"due_today":false}]}
        """
        return try JSONDecoder().decode(RelayTaskList.self, from: Data(json.utf8))
    }
    func testWireFixtureGroupsSortsAndKeepsServerDueFlags() throws {
        let list = try Self.fixture()
        XCTAssertEqual(list.sections.map(\.title), ["Owned", "Unassigned"])
        XCTAssertEqual(list.sections[1].tasks.map(\.id), ["task-overdue", "task-unscheduled"])
        XCTAssertTrue(list.owned[0].due_today)
        XCTAssertTrue(list.sections[1].tasks[0].overdue)
        XCTAssertEqual(list.owned[0].ownerLabel, "example-worker")
        XCTAssertNotNil(list.sections[1].tasks[0].dueDate)
    }
    func testFixtureCreateCompleteSpawnAndStaleRevision() async throws {
        let fixture = try Self.fixture()
        let client = FixtureRelayTasksClient(tasks: fixture.owned + fixture.unassigned)
        var task = RelayTask(title: "Example task")
        try await client.save(task, creating: true)
        let targets = await client.targets()
        try await client.spawn(task, target: targets[0], cli: "codex")
        var list = await client.list()
        XCTAssertEqual(list.owned.first { $0.id == task.id }?.status, "in_progress")
        do { try await client.save(task, creating: false); XCTFail("A stale revision must fail") } catch {}
        task = try XCTUnwrap(list.owned.first { $0.id == task.id }); task.status = "done"
        try await client.save(task, creating: false)
        list = await client.list()
        XCTAssertEqual(list.owned.first { $0.id == task.id }?.status, "done")
    }
    func testTargetPolicyRequiresAllowedAndExcludesEC2() {
        XCTAssertFalse(RelayTaskTarget(target_node: "blocked", name: "Example", allowed: false, harnesses: ["codex"]).isEligible)
        XCTAssertFalse(RelayTaskTarget(target_node: "ip-10-example", name: "Example", allowed: true, harnesses: ["codex"]).isEligible)
        XCTAssertFalse(RelayTaskTarget(target_node: "example", name: "host.ec2.example.test", allowed: true, harnesses: ["codex"]).isEligible)
        let target = RelayTaskTarget(target_node: "example", name: "Example", allowed: true, harnesses: ["codex", "other", "claude"])
        XCTAssertTrue(target.isEligible)
        XCTAssertEqual(target.supportedHarnesses, ["codex", "claude"])
    }
    func testLiveBridgeUsesWorkspaceScopedOperationsAndRevision() async throws {
        let fake = FakeCore()
        fake.on("tasks.request") { params in
            XCTAssertEqual(params["workspace_id"] as? String, "workspace-example")
            XCTAssertEqual(params["operation"] as? String, "update")
            XCTAssertEqual(params["task_id"] as? String, "task-example")
            let body = params["body"] as? [String: Any]
            XCTAssertEqual(body?["revision"] as? Int, 4)
            XCTAssertNil(body?["overdue"])
            XCTAssertNil(body?["owner"])
            XCTAssertNil(body?["owner_kind"])
            return ["ok": true]
        }
        let client = CoreClient(socketPath: fake.path)
        var task = RelayTask(id: "task-example", title: "Example task"); task.revision = 4
        try await CoreRelayTasksClient(core: client, workspaceID: "workspace-example").save(task, creating: false)
    }
    func testPublishedOwnerAndTargetShapes() async throws {
        let fake = FakeCore()
        fake.on("tasks.request") { params in
            if params["operation"] as? String == "targets" {
                return ["targets": [
                    ["target_node": "node-example", "name": "Example", "machine": "example-machine", "allowed": true, "harnesses": ["codex"]],
                    ["target_node": "node-denied", "name": "Example", "machine": "ip-10-example", "allowed": true, "harnesses": ["codex"]]
                ]]
            }
            let body = params["body"] as? [String: Any]
            let owner = body?["owner"] as? [String: Any]
            XCTAssertEqual(owner?["kind"] as? String, "agent")
            XCTAssertEqual(owner?["agent_name"] as? String, "example-worker")
            XCTAssertEqual(owner?["agent_id"] as? String, "agent-example")
            XCTAssertNil(body?["owner_agent_name"])
            return ["ok": true]
        }
        let client = CoreRelayTasksClient(core: CoreClient(socketPath: fake.path), workspaceID: "workspace-example")
        let targets = try await client.targets()
        XCTAssertEqual(targets.map(\.target_node), ["node-example"])
        var task = RelayTask(title: "Example")
        task.owner_kind = "agent"; task.owner_agent_name = "example-worker"; task.owner_agent_id = "agent-example"
        try await client.save(task, creating: true)
        try await client.save(task, creating: false, ownerChanged: true)
    }
    func testLinkedSpawnRefreshRepartitionsFailure() async throws {
        var linked = RelayTask(id: "task-linked", title: "Example")
        linked.owner_kind = "agent"; linked.owner_agent_name = "example-worker"
        linked.spawn_id = "spawn-example"; linked.spawn_state = "accepted"
        var failed = linked
        failed.owner_kind = nil; failed.owner_agent_name = nil; failed.spawn_state = "failed"
        let listObject = try JSONSerialization.jsonObject(with: JSONEncoder().encode(RelayTaskList(owned: [linked])))
        let failedObject = try JSONSerialization.jsonObject(with: JSONEncoder().encode(failed))
        let fake = FakeCore()
        fake.on("tasks.request") { params in
            if params["operation"] as? String == "get" {
                XCTAssertEqual(params["task_id"] as? String, "task-linked")
                XCTAssertNotNil(params["timezone"])
                return ["task": failedObject]
            }
            return listObject
        }
        let list = try await CoreRelayTasksClient(core: CoreClient(socketPath: fake.path), workspaceID: "workspace-example").list()
        XCTAssertTrue(list.owned.isEmpty)
        XCTAssertEqual(list.unassigned.first?.spawn_state, "failed")
    }
    func testUnchangedAgentIdentityPreservesLaunchOwnership() {
        var task = RelayTask(title: "Example")
        task.owner_kind = "agent"; task.owner_agent_name = "example-worker"; task.owner_agent_id = "agent-example"
        var selected = task; selected.owner_agent_id = nil
        XCTAssertTrue(selected.hasSameOwner(as: task))
        selected.owner_agent_name = "another-example-worker"
        XCTAssertFalse(selected.hasSameOwner(as: task))
    }
    func testCalendarDueDateStaysDateOnly() throws {
        var task = RelayTask(title: "Example"); task.due_at = "2026-12-18"
        let date = try XCTUnwrap(task.dueDate)
        XCTAssertEqual(RelayTaskDueDate.string(date, dateOnly: true), "2026-12-18")
        XCTAssertTrue(RelayTaskDueDate.string(date, dateOnly: false).contains("T"))
    }
    func testFailedReceiptIsSurfaced() async throws {
        let fake = FakeCore()
        fake.on("tasks.request") { _ in ["spawn": ["status": "failed", "error": ["message": "Example launch refused"]]] }
        let client = CoreRelayTasksClient(core: CoreClient(socketPath: fake.path), workspaceID: "workspace-example")
        let target = RelayTaskTarget(target_node: "example", name: "Example", allowed: true, harnesses: ["codex"])
        do { try await client.spawn(RelayTask(title: "Example"), target: target, cli: "codex"); XCTFail("A failed receipt must be shown") }
        catch { XCTAssertEqual(error.localizedDescription, "Example launch refused") }
    }
    @MainActor func testRejectedMutationKeepsOwnershipAndShowsServerError() async throws {
        let fake = FakeCore()
        fake.on("tasks.request") { _ in
            throw FakeCore.Failure(kind: "conflict", message: "The task changed. Refresh and try again.")
        }
        let model = TasksModel(client: CoreRelayTasksClient(core: CoreClient(socketPath: fake.path), workspaceID: "workspace-example"))
        model.list = try Self.fixture()
        let before = model.list.unassigned
        let succeeded = await model.perform {
            try await model.client.save(before[0], creating: false)
        }
        XCTAssertFalse(succeeded)
        XCTAssertEqual(model.list.unassigned, before)
        XCTAssertEqual(model.error, "The task changed. Refresh and try again.")
        XCTAssertFalse(model.busy)
    }
    @MainActor func testNativeTasksRenders() async throws {
        let fixture = try Self.fixture()
        let client = FixtureRelayTasksClient(tasks: fixture.owned + fixture.unassigned)
        for width: CGFloat in [760, 1100] {
            for dark in [false, true] {
                let view = TasksView(client: client, initialList: fixture)
                    .environment(\.colorScheme, dark ? .dark : .light)
                    .frame(width: width, height: 600)
                let host = NSHostingView(rootView: view)
                let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false
                window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
                window.contentView = host
                window.orderFront(nil)
                try await Task.sleep(for: .milliseconds(80))
                host.layoutSubtreeIfNeeded()
                XCTAssertLessThanOrEqual(host.fittingSize.width, width + 1)
                if let directory = ProcessInfo.processInfo.environment["TASKS_RENDER_DIR"] {
                    try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
                    let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                    host.cacheDisplay(in: host.bounds, to: bitmap)
                    let data = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
                    try data.write(to: URL(fileURLWithPath: directory).appendingPathComponent("tasks-\(dark ? "dark" : "light")-\(Int(width)).png"))
                }
                window.close()
            }
        }
    }
}
