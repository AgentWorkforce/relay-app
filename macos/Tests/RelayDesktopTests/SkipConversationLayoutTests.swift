import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class SkipConversationLayoutTests: XCTestCase {
    func testLongHomeConversationGrowsBeyondViewportAtNormalAndLargerZoom() async throws {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in
            ["enabled": true, "enabled_by_environment": false, "available": true,
             "backend": "local_provider", "provider": "claude"] as [String: Any]
        }
        let reply = (1...20).map {
            "- Session \($0): A detailed summary of the work completed this week, with enough context to wrap over multiple lines at the minimum window width."
        }.joined(separator: "\n")
        core.on("skip_panel.ask") { _ in ["message": reply, "suggestions": [], "actions": []] as [String: Any] }
        let suite = "skip-layout-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path),
                             manageSystemServices: false, defaults: defaults)
        let panel = model.skipPanel
        let running = Task { await panel.run(identity: model.readIdentity) }
        defer { running.cancel() }
        _ = await eventually { panel.isEnabled }
        XCTAssertTrue(panel.isEnabled)
        panel.show(SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "Session metadata"))
        panel.draft = "Summarize this week's sessions."
        await panel.sendLocal()
        XCTAssertEqual(panel.thread?.turns.last?.content, reply)

        for percent in [100, 150] {
            let host = NSHostingView(rootView: HomePage().environment(model)
                .environment(\.uiZoom, UIZoom(percent: percent)))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 500),
                                  styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            try await Task.sleep(for: .milliseconds(100))
            host.layoutSubtreeIfNeeded()
            func scrollView(in view: NSView) -> NSScrollView? {
                (view as? NSScrollView) ?? view.subviews.lazy.compactMap { scrollView(in: $0) }.first
            }
            let scroll = try XCTUnwrap(scrollView(in: host))
            let document = try XCTUnwrap(scroll.documentView)
            XCTAssertGreaterThan(document.bounds.height, scroll.contentSize.height + 300,
                                 "Long replies must grow and scroll, rather than squeezing into the viewport at \(percent)% zoom")
        }
    }
}
