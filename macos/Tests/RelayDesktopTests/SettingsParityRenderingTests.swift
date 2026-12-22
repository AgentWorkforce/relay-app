import AppKit
import SwiftUI
import Vision
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor final class SettingsParityRenderingTests: XCTestCase {
    func testCompactClockHasNoDayPeriodAndKeepsTheSelectedZone() {
        XCTAssertEqual(RequestCompactLabel.timestamp(0, timeZone: TimeZone(secondsFromGMT: 0)!), "00:00:00")
        XCTAssertEqual(RequestCompactLabel.timestamp(47_109_000, timeZone: TimeZone(secondsFromGMT: 0)!), "13:05:09")
        XCTAssertEqual(RequestCompactLabel.timestamp(0, timeZone: TimeZone(secondsFromGMT: 19_800)!), "05:30:00")
    }

    func testInjectedClockDoesNotChangeCachedCurrentZone() {
        let current = RequestCompactLabel.timestamp(0)
        XCTAssertEqual(RequestCompactLabel.timestamp(0, timeZone: TimeZone(secondsFromGMT: 19_800)!), "05:30:00")
        XCTAssertEqual(RequestCompactLabel.timestamp(0, timeZone: TimeZone(secondsFromGMT: -25_200)!), "17:00:00")
        XCTAssertEqual(RequestCompactLabel.timestamp(0), current)
    }

    func testCompactRequestKeepsItsClockAndColumnsOnOneLine() throws {
        let entry = RequestEntry(durationMs: 650, endpoint: "https://example.invalid/a/very/long/workspace/path",
            failed: true, id: "layout", method: "GET", request: "{}", response: "{}", service: "Cloud", startedAtMs: 0, status: 503)
        for percent in [100, 200] {
            let host = NSHostingView(rootView: RequestCompactLabel(entry: entry)
                .environment(\.uiZoom, UIZoom(percent: percent)).padding(16)
                .frame(width: 640 * Double(percent) / 100).background(Color.white).foregroundStyle(Color.black))
            host.frame.size = host.fittingSize
            let observations = try recognize(host)
            let clock = RequestCompactLabel.timestamp(0)
            func bounds(_ token: String) throws -> CGRect {
                for observation in observations {
                    guard let text = observation.topCandidates(1).first,
                          let range = text.string.range(of: token), let box = try text.boundingBox(for: range) else { continue }
                    return box.boundingBox
                }
                XCTFail("Missing complete single-line token: \(token)")
                return .zero
            }
            let time = try bounds(clock), status = try bounds("503"), duration = try bounds("650 ms")
            XCTAssertLessThan(time.maxX, status.minX)
            XCTAssertLessThan(status.maxX, duration.minX)
            XCTAssertEqual(time.midY, status.midY, accuracy: 0.08)
            XCTAssertEqual(time.midY, duration.midY, accuracy: 0.08)
        }
    }

    func testDiagnosticsHasOneContentHeading() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let suite = "settings-parity-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
            bundledCoreVersion: nil, manageSystemServices: false, defaults: defaults, loginItem: FakeLoginItem())
        defer { model.shutdown() }
        model.page = .settings(.diagnostics)
        let updater = AppUpdater(defaults: defaults, development: true, terminate: {})
        let host = NSHostingView(rootView: WorkspaceShell(relay: model.relay, updater: updater) {
            SettingsPaneView(pane: .diagnostics, updater: updater)
        }.environment(model).environment(\.uiZoom, UIZoom(percent: 100)).background(CloudTheme.background))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 780),
            styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFront(nil)
        defer { window.close() }
        try await Task.sleep(for: .milliseconds(200))
        // Provider rows and scrolling affect whether the sidebar destination is
        // visible. Keep the whole shell, including any duplicate topbar, but
        // recognize only its content column when counting content headings.
        let text = try recognize(host, excludingLeadingWidth: WorkspaceNavigation.width + 1)
            .compactMap { $0.topCandidates(1).first?.string }
        // Vision may join the title with the Copy report button on its row.
        XCTAssertEqual(text.filter { $0 == "Diagnostics" || $0.hasPrefix("Diagnostics ") }.count, 1,
                       "One content title, without a duplicate topbar heading; saw \(text)")
        // Vision can read the apostrophe in "isn't" differently or wrap the
        // line, so look for a stretch of the subtitle without one.
        XCTAssertTrue(SettingsPane.diagnostics.subtitle.contains("what the app sent"))
        XCTAssertEqual(text.filter { $0.contains("what the app sent") }.count, 1, "One subtitle; saw \(text)")
    }

    private func recognize(_ host: NSView, excludingLeadingWidth: CGFloat = 0) throws -> [VNRecognizedTextObservation] {
        host.layoutSubtreeIfNeeded()
        let bitmap = try SessionRenderFixture.bitmap(for: host)
        var image = try XCTUnwrap(bitmap.cgImage)
        if excludingLeadingWidth > 0 {
            let scale = CGFloat(image.width) / host.bounds.width
            let leading = excludingLeadingWidth * scale
            image = try XCTUnwrap(image.cropping(to: CGRect(x: leading, y: 0,
                width: CGFloat(image.width) - leading, height: CGFloat(image.height))))
        }
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
        return request.results ?? []
    }
}
