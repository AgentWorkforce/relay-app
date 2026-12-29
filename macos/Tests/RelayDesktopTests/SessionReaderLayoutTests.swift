import AppKit
import SwiftUI
import XCTest
import Vision
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class SessionReaderLayoutTests: XCTestCase {
    func testSettingsBreadcrumbMatchesSessionBreadcrumbPosition() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let suite = "settings-back-layout-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                             manageSystemServices: false, defaults: defaults)
        let updater = AppUpdater(defaults: defaults, currentVersion: "1.0.0", terminate: {})
        let row = LocalSessionRow.merge(uploads: [Fixture.uploadSession(sessionId: "reader", title: "Read a session")], sessions: [])[0]
        for width in [900.0, 1200.0] {
            var positions: [CGRect] = []
            for page in [DesktopPage.sessions, .settings(.general)] {
                model.page = page
                // Settings can be opened while a transcript is still selected.
                model.selectedLocalSession = row
                let host = NSHostingView(rootView: WorkspaceShell(relay: model.relay, updater: updater) {
                    Color.clear
                }.environment(model))
                let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 650),
                                      styleMask: [.borderless], backing: .buffered, defer: false)
                window.isReleasedWhenClosed = false
                window.contentView = host
                defer { window.close() }
                host.frame = NSRect(x: 0, y: 0, width: width, height: 650)
                try await Task.sleep(for: .milliseconds(150))
                host.layoutSubtreeIfNeeded()
                let bitmap = try SessionRenderFixture.bitmap(for: host)
                if let directory = ProcessInfo.processInfo.environment["READER_RENDER_DIR"] {
                    try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
                    let data = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
                    try data.write(to: URL(fileURLWithPath: directory).appendingPathComponent("back-\(page.isSettings ? "settings" : "reader")-\(Int(width)).png"))
                }
                let request = VNRecognizeTextRequest()
                request.recognitionLevel = .accurate
                request.recognitionLanguages = ["en-US"]
                try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
                // Each line with where Vision found it.
                let lines = (request.results ?? []).compactMap { observation in
                    observation.topCandidates(1).first.map { (text: $0, box: observation.boundingBox) }
                }
                XCTAssertFalse(lines.contains { $0.text.string.contains("Back to sessions") }, "The breadcrumb replaces the back button")
                // The parent crumb: Sessions › title in the reader, Settings › General in Settings.
                let parent = page.isSettings ? "Settings" : "Sessions"
                // Vision sometimes reads the crumb in lower case ("sessions ›").
                let crumb = try XCTUnwrap(lines.first { $0.text.string.lowercased().hasPrefix(parent.lowercased()) && $0.box.minY > 0.9 },
                                          "Expected \(parent) in the title bar, saw \(lines.map(\.text.string))")
                let range = try XCTUnwrap(crumb.text.string.range(of: parent, options: .caseInsensitive))
                let box = try XCTUnwrap(crumb.text.boundingBox(for: range)).boundingBox
                positions.append(CGRect(x: box.minX * width, y: box.minY * 650, width: box.width * width, height: box.height * 650))
                if page.isSettings {
                    let back = try XCTUnwrap(lines.first { $0.text.string.contains("Back to app") }, "Settings' panel starts with Back to app")
                    XCTAssertLessThan(back.box.maxX * width, WorkspaceNavigation.width, "Back to app belongs in the left panel")
                    XCTAssertTrue(lines.contains { $0.text.string.contains("General") && $0.box.minY > 0.9 }, "Settings › the open page")
                }
            }
            XCTAssertGreaterThan(positions[1].minY, 650 * 0.9, "Settings' breadcrumb belongs in the title bar")
            XCTAssertEqual(positions[0].minX, positions[1].minX, accuracy: 3)
            XCTAssertEqual(positions[0].midY, positions[1].midY, accuracy: 3)
        }
    }

    /// Vision may include part of the neighboring chevron in the label range.
    /// Measure the complete back button's ink (icon and text) consistently,
    /// instead of letting page-dependent OCR segmentation choose the left edge.
    /// The text Vision reads in `region` (normalized, origin bottom left).
    private func recognizedText(in bitmap: NSBitmapImageRep, region: CGRect) throws -> String {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["en-US"]
        request.regionOfInterest = region
        try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
    }

    private func renderedBackButtonFrame(_ bitmap: NSBitmapImageRep, region: CGRect, viewSize: CGSize) throws -> CGRect {
        let width = CGFloat(bitmap.pixelsWide), height = CGFloat(bitmap.pixelsHigh)
        let scaleX = width / viewSize.width, scaleY = height / viewSize.height
        // The icon and Label spacing occupy less than 24 points. Include them
        // whether Vision located text alone or joined the icon to its range.
        let pixels = CGRect(x: region.minX * width - 24 * scaleX,
                            y: (1 - region.maxY) * height - 2 * scaleY,
                            width: region.width * width + 26 * scaleX,
                            height: region.height * height + 4 * scaleY).integral
        let left = max(0, Int(pixels.minX)), top = max(0, Int(pixels.minY))
        let right = min(bitmap.pixelsWide - 1, Int(pixels.maxX)), bottom = min(bitmap.pixelsHigh - 1, Int(pixels.maxY))
        let background = try XCTUnwrap(bitmap.colorAt(x: left, y: top)?.usingColorSpace(.deviceRGB))
        var bounds = CGRect.null
        for y in top...bottom {
            for x in left...right {
                guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
                let contrast = max(abs(color.redComponent - background.redComponent),
                                   abs(color.greenComponent - background.greenComponent),
                                   abs(color.blueComponent - background.blueComponent))
                if contrast > 0.25 { bounds = bounds.union(CGRect(x: x, y: y, width: 1, height: 1)) }
            }
        }
        XCTAssertFalse(bounds.isNull, "The visible label has rendered text")
        return CGRect(x: bounds.minX / width * viewSize.width,
                      y: (height - bounds.maxY) / height * viewSize.height,
                      width: bounds.width / width * viewSize.width, height: bounds.height / height * viewSize.height)
    }

    func testTitleUsesSharedHeaderAndActionsUseDetailsPane() async throws {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.open_plan") { _ in ["action": "open_link", "url": "codex://threads/reader",
            "choices": [], "can_resume_default": false] as [String: Any] }
        core.on("sessions.transcript") { _ in ["entries": [[
            "id": "message", "role": "assistant", "kind": "text", "text": "The session is ready to read.",
            "timestamp_ms": 1, "truncated": false]], "next_cursor": NSNull()] as [String: Any] }
        core.on("sessions.list") { _ in ["sessions": [["target": ["kind": "codex", "id": "reader"], "title": "Redesign settings page", "live": true,
            "registration": ["name": "session-helper", "address": "session-helper@desk", "added_by_session": false], "suggested_name": "session-helper"]]] }
        core.on("agents.list") { _ in ["agents": [["name": "session-helper", "address": "session-helper@desk", "added_by_session": false,
            "integrations": [], "registered_at": "2026-10-01T00:00:00Z", "title": "Redesign settings page", "target": ["kind": "codex", "id": "reader"]]], "archived": []] }
        let suite = "session-reader-layout-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                             manageSystemServices: false, defaults: defaults)
        await model.relay.refresh(.sessions)
        await model.relay.refresh(.agents)
        XCTAssertEqual(model.relay.agents.count, 1)
        let row = LocalSessionRow.merge(uploads: [Fixture.uploadSession(sessionId: "reader", title: "Redesign settings page", cwd: "/work/cloud")], sessions: model.relay.sessions)[0]
        let updater = AppUpdater(defaults: defaults, currentVersion: "1.0.0", terminate: {})
        model.page = .sessions
        model.selectedLocalSession = row
        XCTAssertTrue(model.showsSessionDetails, "The prototype opens details by default")
        model.showsSessionDetails = false
        model.selectedLocalSession = row
        XCTAssertFalse(model.showsSessionDetails, "Refreshing the same selection keeps its details choice")
        let other = LocalSessionRow.merge(uploads: [Fixture.uploadSession(sessionId: "another-reader", title: "Another session")], sessions: [])[0]
        model.selectedLocalSession = other
        XCTAssertFalse(model.showsSessionDetails, "Opening another conversation preserves the chosen details visibility")
        model.selectedLocalSession = row
        for (dark, messagingEnabled) in [(false, true), (true, true), (false, false)] {
            model.showsSessionDetails = true
            if !messagingEnabled {
                core.on("sessions.list") { _ in ["sessions": []] }
                core.on("agents.list") { _ in ["agents": [], "archived": []] }
                await model.relay.refresh(.sessions)
                await model.relay.refresh(.agents)
            }
            let host = NSHostingView(rootView: WorkspaceShell(relay: model.relay, updater: updater) {
                LocalSessionsView(relay: model.relay)
            }.environment(model).environment(\.colorScheme, dark ? .dark : .light))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 980, height: 650),
                                  styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
            window.contentView = host
            defer { window.close() }
            host.frame = NSRect(x: 0, y: 0, width: 980, height: 650)
            // The transcript loads asynchronously; a slower runner can still
            // be "Reading local transcript..." after a fixed pause. Render
            // until it shows (bounded), then read the settled frame.
            let detailsEnd = (WorkspaceNavigation.width + SessionDetailsLayout.defaultWidth) / host.bounds.width
            var bitmap = try SessionRenderFixture.bitmap(for: host)
            for _ in 0..<40 {
                try await Task.sleep(nanoseconds: 150_000_000)
                host.layoutSubtreeIfNeeded()
                bitmap = try SessionRenderFixture.bitmap(for: host)
                let shown = try recognizedText(in: bitmap, region: CGRect(x: detailsEnd, y: 0.15, width: 1 - detailsEnd, height: 0.74))
                if shown.contains("The session is ready to read.") { break }
            }
            // One more frame so the details pane finishes drawing too.
            try await Task.sleep(nanoseconds: 150_000_000)
            host.layoutSubtreeIfNeeded()
            bitmap = try SessionRenderFixture.bitmap(for: host)
            let request = VNRecognizeTextRequest()
            request.recognitionLevel = .accurate
            request.recognitionLanguages = ["en-US"]
            try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
            // The redesign has no intervening chat list; details sit to
            // the left of the transcript, under the shared header.
            let words = (request.results ?? []).compactMap { observation -> (String, CGRect)? in
                guard let text = observation.topCandidates(1).first?.string else { return nil }
                return (text, observation.boundingBox)
            }
            if let folder = ProcessInfo.processInfo.environment["RELAY_SESSION_READER_PREVIEW"] {
                try bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: folder).appendingPathComponent("session-header-\(messagingEnabled ? (dark ? "dark" : "light") : "off").png"))
            }
            let titles = words.filter { $0.0.contains(row.title) }
            XCTAssertEqual(titles.count, 1, "Render the session title once")
            let title = try XCTUnwrap(titles.first)
            XCTAssertFalse(words.contains { $0.0.contains("Back to sessions") }, "The breadcrumb replaces the back button")
            // Vision uses normalized coordinates with the origin at the bottom left.
            // Sessions › title; Vision may read both crumbs as one line.
            let crumb = try XCTUnwrap(words.first { $0.0.hasPrefix("Sessions") && $0.1.minY > 0.9 }, "Sessions leads the breadcrumb")
            XCTAssertGreaterThan(title.1.minY, 0.9, "Title belongs in the title bar")
            XCTAssertGreaterThan((1 - title.1.maxY) * host.bounds.height, 7, "Leave space above the title")
            XCTAssertLessThanOrEqual(crumb.1.minX, title.1.minX, "Sessions precedes the session title")
            XCTAssertGreaterThan(crumb.1.minX, WorkspaceNavigation.width / host.bounds.width, "The breadcrumb follows the sidebar's part of the title bar")
            let sharing = try XCTUnwrap(words.first { $0.0 == "Sharing" })
            // Vision may join the label with its value ("Messages Offline");
            // only the row's vertical position is used.
            let messages = try XCTUnwrap(words.first { $0.0 == "Messages" || $0.0.hasPrefix("Messages ") })
            let upload = try XCTUnwrap(words.first { $0.0 == "Upload" })
            XCTAssertLessThan(sharing.1.maxX, detailsEnd, "Sharing belongs in the left details pane")
            // Recognize the button separately when Vision joins neighboring columns.
            let button = VNRecognizeTextRequest()
            button.recognitionLevel = .accurate
            button.recognitionLanguages = ["en-US"]
            let start = WorkspaceNavigation.width / host.bounds.width
            button.regionOfInterest = CGRect(x: start, y: 0.72, width: detailsEnd - start, height: 0.17)
            try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([button])
            let labels = (button.results ?? []).compactMap { $0.topCandidates(1).first?.string }
            XCTAssertTrue(labels.joined(separator: " ").contains("Open in Codex"), "Expected Open in Codex in details, saw \(labels)")
            XCTAssertGreaterThan(messages.1.minY, upload.1.maxY, "Messages precedes Upload")
            // Read the transcript column independently of the sidebar and composer.
            // Vision may split the sentence across multiple observations.
            let transcript = VNRecognizeTextRequest()
            transcript.recognitionLevel = .accurate
            transcript.recognitionLanguages = ["en-US"]
            transcript.regionOfInterest = CGRect(x: detailsEnd, y: 0.15, width: 1 - detailsEnd, height: 0.74)
            try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([transcript])
            let lines = (transcript.results ?? []).compactMap { $0.topCandidates(1).first?.string }
            XCTAssertTrue(lines.joined(separator: " ").contains("The session is ready to read."),
                          "Keep the transcript visible beside details, saw \(lines)")
            XCTAssertFalse(words.contains { $0.0.contains("Save session") })
            if !messagingEnabled {
                XCTAssertFalse(words.contains { $0.0.contains("session-helper") && $0.1.minY < 0.9 }, "No editable agent name without messaging")
                continue
            }
            XCTAssertFalse(words.contains { $0.0.contains("session-helper") && $0.1.minY > 0.9 }, "The agent's name lives in details, not the title bar")
            let agentName = try XCTUnwrap(words.first { $0.0.contains("session-helper") && $0.1.minY < 0.88 }, "The inline name remains visible without scrolling")
            XCTAssertLessThan(agentName.1.maxX, detailsEnd)
            XCTAssertEqual(agentName.1.midY, messages.1.midY, accuracy: 0.02, "Name editing shares the Messages row")
        }
    }
}
