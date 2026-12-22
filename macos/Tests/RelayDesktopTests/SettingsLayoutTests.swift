import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class SettingsLayoutTests: XCTestCase {
    func testClaudeMessageApprovalsStartCollapsed() {
        let delivery = ClaudeDeliveryModel(client: CoreClient(socketPath: "/unused"))
        let host = NSHostingView(rootView: ClaudeDeliverySettings(delivery: delivery).frame(width: 900))
        // Only the disclosure heading occupies space until the person expands it.
        XCTAssertLessThan(host.fittingSize.height, 60)
    }

    func testAccountHealthRequiresVerifiedAccessBeforeConnected() throws {
        func health(_ value: String?, error: String? = nil) throws -> AccountHealthPresentation {
            var account = FakeCore.signedIn
            account["workspace_mismatch"] = false
            account["auth_health"] = value
            account["auth_error"] = error
            let data = try JSONSerialization.data(withJSONObject: account)
            return AccountHealthPresentation(try JSONDecoder().decode(AccountStatus.self, from: data))
        }
        XCTAssertFalse(try health(nil).isHealthy)
        XCTAssertEqual(try health(nil).label, "Checking sign-in")
        XCTAssertTrue(try health("ready").isHealthy)
        XCTAssertEqual(try health("ready").label, "Connected")
        XCTAssertEqual(try health("sign_in_required").label, "Sign in required")
        XCTAssertFalse(try health("offline").isHealthy)
        XCTAssertEqual(try health("offline", error: "Network unavailable").detail, "Network unavailable")
        XCTAssertEqual(try health("workspace_unavailable", error: "No workspace key").label, "Workspace not available")
        XCTAssertEqual(try health("workspace_unavailable", error: "No workspace key").detail,
                       "This computer couldn’t join your Agent Relay workspace: No workspace key")
        XCTAssertFalse(try health("workspace_unavailable").isHealthy)
        XCTAssertFalse(try health("future_state").isHealthy)
    }

    func testUploadedWorkspaceAvatarUsesBoundedRasterData() {
        let image = URL(string: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")!
        XCTAssertNotNil(PersonAvatar.inlineImage(image))
        XCTAssertNil(PersonAvatar.inlineImage(URL(string: "data:image/svg+xml;base64,PHN2Zz4=")))
        XCTAssertNil(PersonAvatar.inlineImage(URL(string: "data:image/png;base64,invalid!")))
    }

    func testAvatarRowsShareOneRequestAndReuseTheLoadedPicture() async {
        let image = NSImage(size: NSSize(width: 24, height: 24))
        var fetches = 0
        let store = PersonAvatarStore { _ in
            fetches += 1
            try? await Task.sleep(nanoseconds: 20_000_000)
            return image
        }
        let url = URL(string: "https://example.com/avatar.png")!
        let first = Task { await store.load(url) }
        let second = Task { await store.load(url) }
        await first.value
        await second.value
        await store.load(url)
        XCTAssertEqual(fetches, 1)
        XCTAssertTrue(store.image(for: url) === image)
    }

    func testAvatarRequestRetriesATemporaryFailureForAllRows() async {
        let image = NSImage(size: NSSize(width: 24, height: 24))
        var fetches = 0
        let store = PersonAvatarStore { _ in
            fetches += 1
            return fetches == 1 ? nil : image
        }
        let url = URL(string: "https://example.com/avatar.png")!
        let first = Task { await store.load(url) }
        let second = Task { await store.load(url) }
        await first.value
        await second.value
        XCTAssertEqual(fetches, 2)
        XCTAssertTrue(store.image(for: url) === image)
    }

    func testAvatarStoreRejectsInsecureURLsBeforeFetching() async {
        var fetches = 0
        let store = PersonAvatarStore { _ in fetches += 1; return nil }
        await store.load(URL(string: "http://example.com/avatar.png")!)
        XCTAssertEqual(fetches, 0)
    }

    func testEverySettingsDestinationHasOneTaskGroup() {
        let groups = SettingsPane.groups
        XCTAssertEqual(groups.first { $0.title == "" }?.panes, [.general])
        let panes = groups.flatMap(\.panes)
        XCTAssertEqual(Set(panes).union([.tools, .opening]), Set(SettingsPane.allCases))
        XCTAssertFalse(panes.contains(.tools), "Providers has its own dynamic sidebar section")
        XCTAssertFalse(panes.contains(.opening))
        XCTAssertTrue(panes.contains(.sharing))
        XCTAssertEqual(SettingsPane.opening.destination, .tools)
        XCTAssertEqual(SettingsPane.sharing.destination, .sharing)
        XCTAssertEqual(panes.count, Set(panes).count)
        XCTAssertEqual(groups.first { $0.title == "Relay" }?.panes, [.relay, .starting])
        XCTAssertEqual(groups.first { $0.title == "Account & app" }?.panes, [.sharing, .account, .diagnostics])
    }

    /// Updates moved into General: there is no Updates page, and whatever
    /// still names the old pane (the core's skip actions, an old Find a
    /// setting key) opens General.
    func testTheOldUpdatesPaneOpensGeneral() {
        XCTAssertFalse(SettingsPane.allCases.map(\.title).contains("Updates"))
        XCTAssertNil(SettingsPane(rawValue: "about"))
        XCTAssertEqual(SettingsPane.named("about"), .general)
        XCTAssertEqual(SettingsPane.named("diagnostics"), .diagnostics)
        XCTAssertNil(SettingsPane.named("secrets"))
        for (label, page) in CommandMenu.settingsIndex {
            XCTAssertNotNil(SettingsPane(rawValue: page), "\(label) is on a page the sidebar has")
        }
        XCTAssertEqual(CommandMenu.settingsIndex.first { $0.label == "Include beta releases" }?.page, "general")
        let defaults = UserDefaults(suiteName: "settings-about-\(UUID())")!
        let model = AppModel(client: CoreClient(socketPath: "/unused"), service: FakeService(status: .enabled),
                             manageSystemServices: false, defaults: defaults)
        XCTAssertTrue(model.performSkipAction(SkipAppAction(kind: .openSettings, pane: "about")))
        XCTAssertEqual(model.page, .settings(.general))
    }

    /// More starts collapsed: only its row takes space until it is clicked.
    func testMoreStartsCollapsedAndShowsItsContentWhenOpened() {
        let content = { Color.clear.frame(height: 400) }
        let collapsed = NSHostingView(rootView: SettingsMoreDisclosure(content: content).frame(width: 640))
        let expanded = NSHostingView(rootView: SettingsMoreDisclosure(expanded: true, content: content).frame(width: 640))
        XCTAssertLessThan(collapsed.fittingSize.height, 60)
        XCTAssertGreaterThan(expanded.fittingSize.height, 400)
        XCTAssertEqual(SettingsMoreCopy.title, "More")
    }

    /// Sharing & privacy, Account and Diagnostics use the design's words.
    func testSettingsPagesUseTheDesignsWords() {
        XCTAssertEqual(SharingMode.displayOrder.map(\.rowTitle),
                       ["Only sessions I choose", "New sessions", "All sessions, old and new"])
        XCTAssertEqual(SharingMode.selected.rowNote, "New sessions stay on this Mac until you turn on Upload for them.")
        XCTAssertEqual(UploadSessionsCopy.description(independent: false),
                       "Uploaded sessions can be read by your workspace. Sessions on the relay always upload.")
        XCTAssertEqual(HistoryRetentionCopy.section, "On this Mac")
        XCTAssertEqual(HistoryRetentionCopy.title, "Keep session history for")
        XCTAssertEqual(ReportsCopy.title, "Share usage and error reports")
        XCTAssertEqual(AccountPageCopy.checkNow, "Check now")
        XCTAssertEqual(DiagnosticsPageCopy.copyReport, "Copy report")
        XCTAssertEqual(CallerRequestsCopy.title, "Waiting for your approval")
    }

    func testSettingsTextContrastInBothAppearances() throws {
        func luminance(_ color: Color, _ appearance: NSAppearance) -> Double {
            var value = 0.0
            appearance.performAsCurrentDrawingAppearance {
                let rgb = NSColor(color).usingColorSpace(.sRGB)!
                func linear(_ c: Double) -> Double { c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
                value = 0.2126 * linear(rgb.redComponent) + 0.7152 * linear(rgb.greenComponent) + 0.0722 * linear(rgb.blueComponent)
            }
            return value
        }
        for name in [NSAppearance.Name.aqua, .darkAqua] {
            let appearance = try XCTUnwrap(NSAppearance(named: name))
            for (foreground, background, minimum) in [(AgentRelayButtonTheme.foreground, AgentRelayButtonTheme.background, 4.5),
                                                      (AgentRelayButtonTheme.foreground, AgentRelayButtonTheme.hover, 4.5),
                                                      (CloudTheme.secondary, CloudTheme.card, 7.0),
                                                      (CloudTheme.settingsDanger, CloudTheme.background, 7.0)] {
                let a = luminance(foreground, appearance), b = luminance(background, appearance)
                XCTAssertGreaterThanOrEqual((max(a, b) + 0.05) / (min(a, b) + 0.05), minimum, "\(name)")
            }
        }
    }

    /// Opt-in native renders for visual review, using a fake socket and no system services.
    func testSettingsFitNarrowAndWideWindows() async throws {
        let core = FakeCore()
        var account = FakeCore.signedIn
        account["workspace_name"] = "Agent Relay"
        account["workspace_count"] = 2
        account["person"] = ["id": "user_1", "name": "Alex Morgan", "email": "alex.morgan@example.com", "avatar_url": NSNull()]
        core.setStatus(FakeCore.snapshot(revision: 2, account: account))
        let suite = "settings-layout-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                             bundledCoreVersion: "1.0.0", manageSystemServices: false, defaults: defaults)
        core.on("settings.get") { _ in AppModelTests.settings(analytics: true) }
        core.on("settings.set") { params in AppModelTests.settings(analytics: params["analytics_enabled"] as? Bool ?? true) }
        core.on("uploader.status") { _ in
            ["running": true, "paused": false, "sharing_mode": "new", "directory": "/tmp/install",
             "collector_replacing": false, "collector_outdated": false,
             "delivery": ["bootstrap_complete": true, "pending_records": 0, "acknowledged_records": 4, "quarantined_records": 0, "skipped_records": 0,
                          "unqueued_changes": 0, "last_acknowledged_ms": NSNull(), "failure": NSNull(), "stopped": false],
             "sessions": ["total": 2, "shared": 1, "excluded": 1], "stage": "up_to_date", "stage_message": NSNull(),
             "needs_start": false, "journal_full": false, "upgrading": false, "stalled": false]
        }
        core.on("uploader.sessions.list") { _ in
            ["sharing_mode": "new", "sessions": [
                ["source": "codex", "session_id": "a", "title": "Fix tests", "is_agent": false, "included": true,
                 "status": "uploaded"],
                ["source": "claude", "session_id": "b", "title": "Docs", "is_agent": false, "included": false,
                 "status": "not_shared"],
            ]]
        }
        core.on("sessions.list") { _ in
            ["sessions": [["target": ["kind": "codex", "id": "a"], "title": "Fix tests", "live": true,
                           "registration": NSNull(), "suggested_name": "fix-tests"]]]
        }
        core.on("agents.list") { _ in ["agents": [], "archived": []] }
        core.on("roster.list") { _ in ["agents": [], "fetched_at_ms": 1, "unread_statuses": []] }
        core.on("uploader.sessions.include") { params in ["updated": (params["session_keys"] as? [String])?.count ?? 0] }
        core.on("uploader.pause") { _ in ["paused": true] }
        core.on("uploader.sharing.set") { params in ["sharing_mode": params["mode"] ?? "new"] }
        defaults.set(Date(), forKey: "lastAppUpdateCheck")
        defaults.set(try JSONEncoder().encode(AppRelease(version: "2026.10.12", downloadURL: URL(string: "https://example.com/update")!, checksumURL: URL(string: "https://example.com/checksum")!)), forKey: "cachedAppUpdateRelease")
        defaults.set("2026.10.11 macOS 15", forKey: "cachedAppUpdateWriter")
        let updater = AppUpdater(defaults: defaults, currentVersion: "2026.10.11", macOSMajorVersion: 15, terminate: {})
        await model.bootstrapIfNeeded()
        for _ in 0..<100 where model.phase != .attached { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertEqual(model.phase, .attached)
        for count in [0, 1, 2] {
            account["workspace_count"] = count
            core.setStatus(FakeCore.snapshot(revision: count + 10, account: account))
            // Account metadata arrives on the status event stream, independently
            // of uploader.status. Wait for that snapshot before checking the menu.
            for _ in 0..<100 where model.account.workspaceCount != count {
                try await Task.sleep(for: .milliseconds(10))
            }
            XCTAssertEqual(model.account.workspaceCount, count)
            XCTAssertEqual(model.hasMultipleWorkspaces, count > 1)
        }
        defer { model.shutdown(); core.stop(); defaults.removePersistentDomain(forName: suite) }
        for dark in [true, false] {
            for width in [900.0, 1200.0] {
                for page in [SettingsPane.account, .general, .diagnostics, .sharing, .relay, .opening].map(DesktopPage.settings) + [.sessions] {
                    model.page = page
                    let name = { if case .settings(let pane) = page { return pane.rawValue }; return "sessions" }()
                    let view = WorkspaceShell(relay: model.relay, updater: updater) {
                        if case .settings(let pane) = page {
                            SettingsPaneView(pane: pane, updater: updater)
                        } else {
                            LocalSessionsView(relay: model.relay)
                        }
                    }
                    .environment(model)
                    .background(CloudTheme.background)
                    .preferredColorScheme(dark ? .dark : .light)
                    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 780),
                                          styleMask: [.titled], backing: .buffered, defer: false)
                    window.isReleasedWhenClosed = false
                    window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
                    let host = NSHostingView(rootView: view)
                    window.contentView = host
                    window.orderFront(nil)
                    try await Task.sleep(for: .milliseconds(80))
                    host.layoutSubtreeIfNeeded()
                    XCTAssertEqual(host.bounds.width, width, accuracy: 1, "\(name) expands the window")
                    func checkScroll(_ view: NSView) {
                        if let scroll = view as? NSScrollView, let document = scroll.documentView,
                           !(page == .sessions && scroll.hasHorizontalScroller) {
                            XCTAssertLessThanOrEqual(document.frame.width, scroll.contentSize.width + 1, "\(name) horizontal overflow")
                        }
                        view.subviews.forEach(checkScroll)
                    }
                    checkScroll(host)
                    if let directory = ProcessInfo.processInfo.environment["SETTINGS_RENDER_DIR"] {
                        try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
                        let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                        host.cacheDisplay(in: host.bounds, to: bitmap)
                        let data = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
                        try data.write(to: URL(fileURLWithPath: directory).appendingPathComponent("\(name)-\(dark ? "dark" : "light")-\(Int(width)).png"))
                    }
                    window.close()
                }
            }
        }
    }
}
