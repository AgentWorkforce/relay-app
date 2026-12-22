import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
import RelayDesktopCore

/// Renders the real main window for each page the design prototype has, so
/// the two can be compared side by side (docs/design/prototype-parity.md).
/// Run only on request: `PARITY_CAPTURE_DIR=/path swift test --filter
/// PrototypeParityCaptureTests`. It writes `<page>.png` at 1280×800, dark,
/// the prototype's own window size.
@MainActor final class PrototypeParityCaptureTests: XCTestCase {
    private static let sessions: [(String, String, String, Bool)] = [
        ("Validate cache invalidation", "relay-desktop", "claude", true),
        ("Review first-run setup", "relay-web", "codex", true),
        ("Handle duplicate payment events", "billing", "claude", false),
        ("Deploy the edge workers to staging", "edge", "codex", true),
        ("Add the rand crate to relay-node", "relay", "claude", false),
        ("Merge the settings search into main", "relay-desktop", "codex", false),
    ]

    func testCapturePages() async throws {
        guard let root = ProcessInfo.processInfo.environment["PARITY_CAPTURE_DIR"], !root.isEmpty else {
            throw XCTSkip("Set PARITY_CAPTURE_DIR to capture the prototype comparison pages")
        }
        let directory = URL(fileURLWithPath: root, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let core = FakeCore()
        defer { core.stop() }
        let now = Int(Date().timeIntervalSince1970 * 1000)
        let rows: [[String: Any]] = Self.sessions.enumerated().map { index, session in
            ["target": ["kind": session.2, "id": "parity-\(index)"], "title": session.0,
             "cwd": "/work/\(session.1)", "live": session.3, "registration": NSNull(),
             "suggested_name": session.0.lowercased().replacingOccurrences(of: " ", with: "-"),
             "updated_at_ms": now - index * 7 * 60_000]
        }
        core.on("sessions.list") { _ in ["sessions": rows] }
        core.on("uploader.sessions.query") { _ in
            ["sessions": [], "local_sessions": rows, "verification_pending": false,
             "revision": 1, "unchanged": false, "candidates_scanned": 0, "next_cursor": NSNull()]
        }
        core.on("sessions.transcript") { _ in ["entries": [
            ["id": "ask", "role": "user", "kind": "text", "timestamp_ms": now - 600_000, "truncated": false,
             "text": "The cache tests fail about one run in five on CI. Find out why and fix it."],
            ["id": "done", "role": "assistant", "kind": "text", "timestamp_ms": now - 60_000, "truncated": false,
             "text": "The test waited a fixed 200 ms for the invalidation; it now waits for the event instead. 20 of 20 runs pass."],
        ], "next_cursor": NSNull()] as [String: Any] }
        core.on("skip_panel.state") { _ in
            ["enabled": true, "enabled_by_environment": false, "available": true,
             "backend": "local_provider", "provider": "claude"] as [String: Any]
        }
        let items = [
            OwnerInboxItem(alerted: false, createdAt: "2026-12-22T09:50:00Z", expiresAt: "2026-12-22T10:02:00Z",
                           kind: .approval, requestId: "apq_parity0001", requesterName: "edge-builder", severity: .urgent),
            OwnerInboxItem(alerted: false, createdAt: "2026-12-22T09:47:00Z", kind: .approval,
                           requestId: "apq_parity0002", requesterName: "edge-builder", severity: .normal),
            OwnerInboxItem(alerted: false, createdAt: "2026-12-22T09:59:00Z", kind: .question,
                           question: "Should I also retry the upload once before failing?", requestId: "huq_parity0003",
                           requesterName: "fix-tests", severity: .normal),
        ]
        let inbox = OwnerInboxState(count: items.count, items: items, notificationStatus: "ready", revision: 1,
                                    signedIn: true, status: "ready", truncated: false, withdrawn: [])
        let wire = try XCTUnwrap(try JSONSerialization.jsonObject(with: JSONEncoder().encode(inbox)) as? [String: Any])
        core.on("owner_inbox.status") { _ in wire }
        core.setStatus(FakeCore.snapshot(revision: 2, account: FakeCore.signedIn))
        let defaults = UserDefaults(suiteName: "parity-capture-\(UUID())")!
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                             bundledCoreVersion: nil, manageSystemServices: false, defaults: defaults)
        await model.bootstrapIfNeeded()
        defer { model.shutdown() }
        _ = await eventually { model.isCoreConnected && model.queriedLocalSessions != nil }
        let host = NSHostingView(rootView: MainWindowView().environment(model).defaultAppStorage(defaults))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
                              styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        model.windowVisibilityChanged(true)
        defer { window.close() }
        let enabled = await eventually(10) { model.skipPanel.isEnabled }
        XCTAssertTrue(enabled, "The Orchestrator home needs the local assistant enabled")

        func capture(_ name: String) async throws {
            for _ in 0..<12 {
                host.layoutSubtreeIfNeeded()
                try await Task.sleep(for: .milliseconds(60))
            }
            let bitmap = try SessionRenderFixture.bitmap(for: host)
            let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
            try png.write(to: directory.appendingPathComponent("\(name).png"))
        }

        model.showHome()
        try await capture("orchestrator")
        model.showOwnerInbox()
        try await capture("inbox")
        model.showLocalSessions(search: "")
        try await capture("sessions")
        if let row = model.localSessionRows.first {
            model.selectedLocalSession = row
            try await capture("session")
            model.selectedLocalSession = nil
        }
        model.showAgents()
        try await capture("agents")
        model.page = .settings(.general)
        try await capture("settings")
        for (pane, name) in [(SettingsPane.tools, "settings-agents"), (.relay, "settings-messages"),
                             (.starting, "settings-starting"), (.sharing, "settings-sharing"),
                             (.account, "settings-account"), (.diagnostics, "settings-diagnostics")] {
            model.page = .settings(pane)
            try await capture(name)
        }
    }
}
