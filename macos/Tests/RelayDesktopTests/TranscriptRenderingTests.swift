import AppKit
import SwiftUI
import XCTest
import Vision
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor private final class TranscriptRenderWindow: NSWindow {
    override var canBecomeKey: Bool { true }
}

@MainActor final class TranscriptRenderingTests: XCTestCase {
    private var captureIndex = 0

    func testPastedPNGAppearsWithoutOpeningDisclosure() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("clipboard-\(UUID()).png")
        defer { try? FileManager.default.removeItem(at: file) }
        let sample = NSImage(size: NSSize(width: 100, height: 100), flipped: false) { rect in
            NSColor.green.setFill()
            rect.fill()
            return true
        }
        let bitmap = try XCTUnwrap(NSBitmapImageRep(data: XCTUnwrap(sample.tiffRepresentation)))
        try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: file)
        let host = NSHostingView(rootView: TranscriptAttachment(path: file.path).frame(width: 240, height: 280))
        let window = TranscriptRenderWindow(contentRect: NSRect(x: 0, y: 0, width: 240, height: 280),
                                            styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        for _ in 0..<50 {
            try await Task.sleep(for: .milliseconds(50))
            host.layoutSubtreeIfNeeded()
            let rendered = NSBitmapImageRep(cgImage: try captureImage(in: host))
            if let pixel = rendered.colorAt(x: rendered.pixelsWide / 2, y: rendered.pixelsHigh / 2)?.usingColorSpace(.deviceRGB),
               pixel.greenComponent > 0.8, pixel.redComponent < 0.3, pixel.blueComponent < 0.3 { return }
        }
        XCTFail("The green clipboard preview never appeared")
    }

    func testReaderDisclosuresAndDetailsRenderAndRespondToClicks() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let oversized = (["| A | Overflow |" + Array(repeating: " x |", count: 31).joined(),
                          "|" + Array(repeating: " --- |", count: 33).joined(),
                          "| Extraordinary | Boundary |" + Array(repeating: " x |", count: 31).joined()]).joined(separator: "\n")
        core.on("sessions.transcript") { _ in ["entries": [
            ["id":"context", "role":"user", "kind":"context", "text":"PRIVATE SETUP BODY", "timestamp_ms":1, "truncated":false],
            ["id":"tool", "role":"assistant", "kind":"tool_use", "text":"PRIVATE TOOL BODY", "timestamp_ms":2, "truncated":false],
            ["id":"image", "role":"user", "kind":"text", "text":"", "image_path":"/missing-reader-test-image.png", "timestamp_ms":3, "truncated":false],
            ["id":"answer", "role":"assistant", "kind":"text", "text":"Visible answer\n\n| Files | Messages |\n| --- | --- |\n| Shared files | Interruptions |" + "\n\n" + oversized, "timestamp_ms":4, "truncated":false]
        ], "next_cursor":NSNull()] as [String:Any] }
        let client = CoreClient(socketPath: core.path)
        let suite = "reader-render-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let app = AppModel(client: client, manageSystemServices: false, defaults: defaults)
        let updater = AppUpdater(defaults: defaults, currentVersion: "1.0.0", terminate: {})
        let row = LocalSessionRow.merge(uploads: [Fixture.uploadSession(sessionId: "reader", title: "Read a session")], sessions: [])[0]
        app.page = .sessions
        app.selectedLocalSession = row
        app.showsSessionDetails = false
        let host = NSHostingView(rootView: WorkspaceShell(relay: app.relay, updater: updater) {
            LocalTranscriptView(row: row, client: client, relay: app.relay)
        }.environment(app))
        let window = TranscriptRenderWindow(contentRect: NSRect(x:0, y:0, width:1100, height:760), styleMask:[.borderless], backing:.buffered, defer:false)
        window.isReleasedWhenClosed = false
        // CI renders light; pin it so a dark-mode Mac reads the same image.
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = host
        host.frame = NSRect(x: 0, y: 0, width: 1100, height: 760)
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        for _ in 0..<100 where core.callCount("sessions.transcript") == 0 {
            try await Task.sleep(for: .milliseconds(20))
        }
        try await Task.sleep(for: .milliseconds(250))
        host.layoutSubtreeIfNeeded()
        // Pipe-heavy rows confuse Vision's full-image text direction detector.
        // Read the reader's leading columns in crops, retaining every assertion.
        let leading = readerCrops(in: host)
        let initial = try recognized(in: host).map(\.text).joined(separator:"\n")
        for label in ["Activity", "System prompt", "Attached image", "Image unavailable", "Visible answer", "Shared files", "Interruptions", "Overflow", "Boundary"] {
            XCTAssertTrue(initial.contains(label), "Missing rendered label: \(label)\n\(initial)")
        }
        for hidden in ["PRIVATE SETUP BODY", "PRIVATE TOOL BODY", "tool calls", "Refresh transcript"] {
            XCTAssertFalse(initial.contains(hidden), "Closed reader content appeared: \(hidden)")
        }
        try await click("Attached image", in: host, window: window)
        XCTAssertFalse(try recognized(in: host).contains { $0.text.contains("Image unavailable") })
        let header = try wordBounds("Messages", in: host, regions: leading)
        let value = try wordBounds("Interruptions", in: host, regions: leading)
        // Vision estimates a word offset inside a whole row. Use that estimate
        // to locate the rendered first glyph, including the narrow I in Interruptions.
        let bitmap = try SessionRenderFixture.bitmap(for: host)
        func columnStart(_ box: CGRect) throws -> CGFloat {
            let size = host.bounds.size
            let rect = box.applying(CGAffineTransform(scaleX: size.width, y: size.height))
            return try leadingGlyphInk(bitmap, size: size, near: rect, minimumWidth: 1).minX
        }
        XCTAssertEqual(try columnStart(header), try columnStart(value), accuracy: 8,
                       "The rendered Markdown must align table columns; a zero budget would render raw pipes with different offsets")
        let overflowHeader = try wordBounds("Overflow", in: host, regions: leading)
        let overflowValue = try wordBounds("Boundary", in: host, regions: leading)
        XCTAssertGreaterThan(abs(overflowHeader.minX - overflowValue.minX) * host.bounds.width, 20,
                             "An oversized table stays as pipe text rather than allocating a grid")
        XCTAssertFalse(app.showsSessionDetails)
        try await click("System prompt", in: host, window: window)
        XCTAssertTrue(try recognized(in: host).contains { $0.text.contains("PRIVATE SETUP BODY") })
        // Show details sits at the conversation's top left, 24 points under
        // the 40-point title bar and 16 in from the side panel.
        try await click(at: CGPoint(x: WorkspaceNavigation.width + 16 + 14, y: host.bounds.height - (40 + 24 + 14)), window: window, host: host)
        XCTAssertTrue(app.showsSessionDetails)
        let details = try recognized(in: host).map(\.text).joined(separator: "\n")
        for label in ["Sharing", "Messages", "Upload"] {
            XCTAssertTrue(details.contains(label), "Missing details control: \(label)\n\(details)")
        }
    }

    /// Crops of the reader's leading columns, right of the window's side
    /// panel. Which crop Vision reads a pipe-heavy row in varies with the
    /// image and the macOS release (CI runs macOS 15), so words are looked
    /// for in each.
    private func readerCrops(in host: NSView) -> [CGRect] {
        let width = host.bounds.width
        let start = WorkspaceNavigation.width
        return [(start, 420), (start - 40, 300), (start, 220)].map { x, span in
            CGRect(x: x / width, y: 0, width: min(1 - x / width, span / width), height: 1)
        }
    }

    private func wordBounds(_ word: String, in host: NSView, regions: [CGRect]) throws -> CGRect {
        let image = try captureImage(in: host)
        for region in regions {
            for observation in try observations(in: image, region: region) {
                guard let candidate = observation.topCandidates(1).first,
                      let range = candidate.string.range(of: word),
                      let rectangle = try candidate.boundingBox(for: range) else { continue }
                let box = rectangle.boundingBox
                return CGRect(x: region.minX + box.minX * region.width, y: region.minY + box.minY * region.height,
                              width: box.width * region.width, height: box.height * region.height)
            }
        }
        XCTFail("Missing rendered word: \(word)")
        throw NSError(domain: "TranscriptRenderingTests", code: 1)
    }

    private func captureImage(in host: NSView) throws -> CGImage {
        // Always 2x: CI's headless runners capture at 1x, where Vision misses
        // words of this size that it reads at a Retina display's 2x.
        let scale: CGFloat = 2
        let bitmap = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(host.bounds.width * scale),
            pixelsHigh: Int(host.bounds.height * scale), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        bitmap.size = host.bounds.size
        host.cacheDisplay(in: host.bounds, to: bitmap)
        if let directory = ProcessInfo.processInfo.environment["SESSION_COLUMNS_PREVIEW"] {
            try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
            let data = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
            try data.write(to: URL(fileURLWithPath: directory).appendingPathComponent("transcript-reader-\(captureIndex).png"))
            captureIndex += 1
        }
        return try XCTUnwrap(bitmap.cgImage)
    }

    private func observations(in image: CGImage, region: CGRect) throws -> [VNRecognizedTextObservation] {
        let pixels = CGRect(x: region.minX * CGFloat(image.width), y: (1 - region.maxY) * CGFloat(image.height),
                            width: region.width * CGFloat(image.width), height: region.height * CGFloat(image.height))
        let crop = try XCTUnwrap(image.cropping(to: pixels))
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["en-US"]
        try VNImageRequestHandler(cgImage: crop, options: [:]).perform([request])
        return request.results ?? []
    }

    private func recognized(in host: NSView) throws -> [(text:String, bounds:CGRect)] {
        let image = try captureImage(in: host)
        let header = min(1, 90 / host.bounds.height)
        // Dense pipe rows can confuse full-image direction detection. Keep
        // controls independently readable and map every crop back to the window.
        let regions = [CGRect(x: 0, y: 0, width: 1, height: 1),
                       CGRect(x: 0, y: 1 - header, width: 1, height: header),
                       CGRect(x: 0.7, y: 0, width: 0.3, height: 1)] + readerCrops(in: host)
        return try regions.flatMap { region in
            try observations(in: image, region: region).compactMap { observation in
                guard let candidate = observation.topCandidates(1).first else { return nil }
                let box = observation.boundingBox
                return (candidate.string, CGRect(x: region.minX + box.minX * region.width,
                    y: region.minY + box.minY * region.height, width: box.width * region.width, height: box.height * region.height))
            }
        }
    }

    private func click(at point: CGPoint, window: NSWindow, host: NSView) async throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0))
            window.sendEvent(event)
        }
        try await Task.sleep(for: .milliseconds(200))
        host.layoutSubtreeIfNeeded()
    }

    private func click(_ label:String, in host:NSView, window:NSWindow) async throws {
        let observations = try recognized(in:host)
        let control = try XCTUnwrap(observations.first { $0.text.contains(label) }, "Missing control: \(label)")
        let point = CGPoint(x:control.bounds.midX * host.bounds.width, y:control.bounds.midY * host.bounds.height)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with:type, location:point, modifierFlags:[], timestamp:ProcessInfo.processInfo.systemUptime, windowNumber:window.windowNumber, context:nil, eventNumber:0, clickCount:1, pressure:type == .leftMouseDown ? 1 : 0))
            window.sendEvent(event)
        }
        try await Task.sleep(for:.milliseconds(200))
        host.layoutSubtreeIfNeeded()
    }
}
