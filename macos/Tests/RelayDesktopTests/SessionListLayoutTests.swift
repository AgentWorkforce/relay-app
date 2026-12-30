import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor final class SessionListLayoutTests: XCTestCase {
    /// The list reads Skip's project view while it shows, groups by it, and
    /// leads with what needs the person.
    func testListGroupsByWorkGroupFromTheProjectView() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let client = CoreClient(socketPath: core.path)
        let suite = "session-list-layout-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        func session(_ id: String, _ title: String, _ ms: Int64) -> [String: Any] {
            ["source": "codex", "session_id": id, "title": title, "cwd": "/workspace/relay-desktop", "is_agent": false,
             "included": id != "deck", "status": id == "deck" ? "not_shared" : "uploaded", "last_activity_ms": ms,
             "models": ["gpt-6"], "reasoning_effort": "medium"]
        }
        core.on("uploader.sessions.list") { _ in
            ["sharing_mode": "new", "sessions": [
                session("merge", "Triage and merge burn PRs", 1_700_000_000_000),
                session("issues", "Select issues for subagents", 1_700_000_400_000),
                session("deck", "Build Agent Relay fundraise deck", 1_700_000_200_000)]]
        }
        func work(_ id: String, _ title: String, _ state: String, _ reason: String) -> [String: Any] {
            ["key": "codex:" + id, "session_id": id, "source": "codex", "title": title, "state": state, "reason": reason]
        }
        core.on("chat.projects") { _ in
            ["stale": false, "refreshing": false, "report": [
                "generated_at": "2026-11-28T00:00:00Z",
                "briefing": ["headline": "", "stuck": [String](), "moving": [String](), "ready": [String]()],
                "projects": [[
                    "id": "p1", "name": "Relay desktop burn-down", "summary": "Merging the PR backlog and fanning issues out to subagents",
                    "state": "needs_you", "repositories": ["relay-desktop"], "sessions": [
                        work("merge", "Triage and merge burn PRs", "needs_you", "Waiting for approval to merge 3 PRs"),
                        work("issues", "Select issues for subagents", "working", "Spawning 4 subagents for the issue batch")]]]]]
        }
        // The status is the harness's own record: Skip calling the work
        // "needs you" does not make it one.
        core.on("sessions.activity") { _ in
            ["sessions": [[String: Any]](), "history": [
                ["source": "codex", "session_id": "merge", "state": "waiting_for_you", "as_of_ms": 1_700_000_000_000]]]
        }
        let model = AppModel(client: client, service: FakeService(status: .enabled), bundledCoreVersion: "1.0.0", manageSystemServices: false, defaults: defaults)
        core.setStatus(FakeCore.snapshot(revision: 2, account: FakeCore.signedIn))
        await model.bootstrapIfNeeded()
        defer { model.shutdown() }
        for _ in 0..<100 where model.sessions.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.sessions.count, 3)
        model.sessionGrouping = .workGroup
        model.sessionSort = LocalSessionSort(column: .attention)
        model.showsSessionDetailPane = true
        model.focusedSessionID = "codex:merge"

        let host = NSHostingView(rootView: LocalSessionsView(relay: RelayModel(client: client))
            .environment(model).environment(\.colorScheme, .dark).background(CloudTheme.background))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 520), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        defer { window.close() }
        host.frame = NSRect(x: 0, y: 0, width: 1280, height: 520)
        for _ in 0..<300 where model.sessionWork.isEmpty || model.sessionLiveByKey.isEmpty || model.sessionResults.groups.count < 2 {
            try await Task.sleep(for: .milliseconds(10))
            host.layoutSubtreeIfNeeded()
        }
        let groups = model.sessionResults.groups
        XCTAssertEqual(groups.map(\.key), ["Relay desktop burn-down", SessionWorkIndex.ungrouped])
        XCTAssertEqual(groups.first?.rows.map(\.id), ["codex:merge", "codex:issues"], "What needs the person leads its group")
        XCTAssertEqual(groups.first?.attention[.needsYou], 1)
        XCTAssertEqual(groups.first?.summary, "Merging the PR backlog and fanning issues out to subagents")
        try await Task.sleep(for: .milliseconds(200))
        host.layoutSubtreeIfNeeded()
        if let folder = ProcessInfo.processInfo.environment["SESSION_COLUMNS_PREVIEW"] {
            let bitmap = try SessionRenderFixture.bitmap(for: host)
            try bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: folder).appendingPathComponent("session-list-layout.png"))
        }
    }
}
