import AppKit
import SwiftUI
import XCTest
import Vision
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor private func titleRect(_ rect: CGRect) -> [String: Double] {
    ["x": rect.minX, "y": rect.minY, "width": rect.width, "height": rect.height]
}

@MainActor func leadingGlyphInk(_ bitmap: NSBitmapImageRep, size: CGSize, near rect: CGRect, minimumWidth: CGFloat = 2) throws -> CGRect {
    // OCR/native rectangles only locate a small search region. Measure the
    // rendered ink itself in both states, at the bitmap's actual scale.
    let sx = CGFloat(bitmap.pixelsWide) / size.width
    let sy = CGFloat(bitmap.pixelsHigh) / size.height
    let left = max(0, Int(floor((rect.minX - 8) * sx)))
    let right = min(bitmap.pixelsWide, Int(ceil((rect.minX + 16) * sx)))
    let top = max(0, Int(floor((size.height - rect.midY - 12) * sy)))
    let bottom = min(bitmap.pixelsHigh, Int(ceil((size.height - rect.midY + 12) * sy)))
    let w = try XCTUnwrap(right > left ? right - left : nil)
    let h = try XCTUnwrap(bottom > top ? bottom - top : nil)
    func luminance(_ x: Int, _ y: Int) throws -> CGFloat {
        let c = try XCTUnwrap(bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB))
        return 0.2126 * c.redComponent + 0.7152 * c.greenComponent + 0.0722 * c.blueComponent
    }
    let background = try (luminance(left, top) + luminance(right - 1, top) + luminance(left, bottom - 1) + luminance(right - 1, bottom - 1)) / 4
    var ink = [Bool](repeating: false, count: w * h)
    for y in 0..<h { for x in 0..<w {
        let l = try luminance(left + x, top + y)
        ink[y * w + x] = background > 0.5 ? l < background - 0.3 : l > background + 0.3
    }}
    var components: [CGRect] = []
    for start in ink.indices where ink[start] {
        var queue = [start], index = 0
        ink[start] = false
        var minX = start % w, maxX = minX, minY = start / w, maxY = minY
        while index < queue.count {
            let p = queue[index]; index += 1
            let x = p % w, y = p / w
            minX = min(minX, x); maxX = max(maxX, x); minY = min(minY, y); maxY = max(maxY, y)
            for (nx, ny) in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)] where nx >= 0 && nx < w && ny >= 0 && ny < h {
                let n = ny * w + nx
                if ink[n] { ink[n] = false; queue.append(n) }
            }
        }
        let b = CGRect(x: CGFloat(left + minX) / sx, y: size.height - CGFloat(top + maxY + 1) / sy,
                       width: CGFloat(maxX-minX+1) / sx, height: CGFloat(maxY-minY+1) / sy)
        // Vision can extend the title box into the adjacent app icon. Its clipped
        // right edge touches the left boundary of this sample, unlike the first glyph.
        guard minX > 0 else { continue }
        // Exclude the thin insertion caret and horizontal focus decoration.
        if b.width >= minimumWidth && b.height >= 5 { components.append(b) }
    }
    return try XCTUnwrap(components.min(by: { $0.minX < $1.minX }))
}

@MainActor func titleText(in host: NSView, diagnostics: URL? = nil) throws -> [String: CGRect] {
    // Keep the full-frame recognition for visibility and coarse location.
    // Re-recognizing a crop can change segmentation or lose the exact title.
    let bitmap = try SessionRenderFixture.bitmap(for: host)
    if let diagnostics {
        try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
            .write(to: diagnostics.appendingPathExtension("png"))
    }
    var result: [String: CGRect] = [:]
    var observations: [[String: Any]] = []
    func recognize(_ image: CGImage, height: CGFloat, x: CGFloat = 0) throws {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["en-US"]
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
        for observation in request.results ?? [] {
            guard let text = observation.topCandidates(1).first else { continue }
            var matches: [String: [String: Double]] = [:]
            // Extract individual labels even when Vision combines adjacent controls.
            for label in ["Rename title", "Done", "Cancel", "Polish session titles", "Polish", "Codex", "Back to sessions", "Sessions"] {
                // "Sessions" counts only as the breadcrumb on the title's line, not the sidebar's place.
                if label == "Sessions", !text.string.contains("Polish") { continue }
                guard let range = text.string.range(of: label), let box = try text.boundingBox(for: range) else { continue }
                let width = CGFloat(image.width) * host.bounds.width / CGFloat(bitmap.pixelsWide)
                let rect = CGRect(x: x + box.boundingBox.minX * width,
                    y: host.bounds.height - (1 - box.boundingBox.minY) * height,
                    width: box.boundingBox.width * width, height: box.boundingBox.height * height)
                if result[label] == nil { result[label] = rect }
                matches[label] = titleRect(rect)
            }
            observations.append(["text": text.string, "confidence": text.confidence,
                                 "normalized_box": titleRect(observation.boundingBox), "matches": matches])
        }
    }
    let full = try XCTUnwrap(bitmap.cgImage)
    try recognize(full, height: host.bounds.height)
    // Vision can join the title and Rename button into one misspelled line.
    // Retry exact labels in the header, retaining full-frame matches and click coordinates.
    if result["Rename title"] == nil || result["Polish session titles"] == nil {
        let pixels = ceil(80 * CGFloat(full.height) / host.bounds.height)
        let strip = try XCTUnwrap(full.cropping(to: CGRect(x: 0, y: 0, width: CGFloat(full.width), height: pixels)))
        let height = pixels * host.bounds.height / CGFloat(full.height)
        try recognize(strip, height: height)
        // Remove the navigation controls and Details to give small labels more resolution.
        let inset = floor(CGFloat(strip.width) * 0.20)
        let center = try XCTUnwrap(strip.cropping(to: CGRect(x: inset, y: 0,
            width: CGFloat(strip.width) - 2 * inset, height: pixels)))
        try recognize(center, height: height, x: inset * host.bounds.width / CGFloat(full.width))
    }
    if let diagnostics {
        try JSONSerialization.data(withJSONObject: ["observations": observations,
            "selected_labels": result.mapValues(titleRect), "host_bounds": titleRect(host.bounds),
            "host_flipped": host.isFlipped,
            "bitmap_pixels": ["width": bitmap.pixelsWide, "height": bitmap.pixelsHigh]],
            options: [.prettyPrinted, .sortedKeys])
            .write(to: diagnostics.appendingPathExtension("json"))
    }
    return result
}

@MainActor private func clickTitleControl(_ point: CGPoint, window: NSWindow) {
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        window.sendEvent(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!)
    }
}

@MainActor final class SessionTitleHeaderTests: XCTestCase {
    func testActualHeaderRendersSeamlesslyAndReloadsCapabilityAfterReconnect() async throws {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.title.capability") { _ in ["supported": true] }
        core.on("sessions.overview.get") { params in
            ["sessionId": params["session_id"]!, "requests": [], "analyses": [[
                "id": "brief", "sessionId": params["session_id"]!, "sourceProvider": "codex", "status": "completed",
                "result": ["brief": ["title": "Polish the session title editor", "description": "Saved summary"]]]]]
        }
        let client = CoreClient(socketPath: core.path)
        let defaults = UserDefaults(suiteName: "title-header-\(UUID())")!
        let app = AppModel(client: client, manageSystemServices: false, defaults: defaults)
        let updater = AppUpdater(defaults: defaults, currentVersion: "1.0.0", terminate: {})
        let title = "Polish session titles"
        let row = LocalSessionRow.merge(uploads: [Fixture.uploadSession(sessionId: "header", title: title, cwd: "/work/relay-desktop", status: .uploaded)], sessions: [])[0]
        app.page = .sessions
        app.selectedLocalSession = row
        let renderRoot = ProcessInfo.processInfo.environment["REQUEST_RENDER_DIR"].flatMap { $0.isEmpty ? nil : $0 }
        let directory = renderRoot.map {
            URL(fileURLWithPath: $0, isDirectory: true).appendingPathComponent("session-title-header", isDirectory: true)
        } ?? URL(fileURLWithPath: "/tmp/relay-title-polish", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        for (dark, width) in [(false, 1100.0), (true, 1100.0), (false, 980.0)] {
            let theme = dark ? "dark" : "light"
            func diagnostic(_ state: String) -> URL {
                directory.appendingPathComponent("\(theme)-\(Int(width))-\(state)")
            }
            let host = NSHostingView(rootView: WorkspaceShell(relay: app.relay, updater: updater) {
                Color.clear
            }.environment(app).environment(\.colorScheme, dark ? .dark : .light))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 240),
                styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
            window.contentView = host
            window.makeKeyAndOrderFront(nil)
            defer { window.close() }
            func settle() async throws {
                try await Task.sleep(for: .milliseconds(180))
                host.layoutSubtreeIfNeeded()
            }
            func snapshot(_ state: String) throws {
                let bitmap = try SessionRenderFixture.bitmap(for: host)
                let image = try XCTUnwrap(bitmap.cgImage)
                let scale = CGFloat(image.width) / width
                let header = try XCTUnwrap(image.cropping(to: CGRect(x: 0, y: 0, width: CGFloat(image.width), height: 64 * scale)))
                let png = try XCTUnwrap(NSBitmapImageRep(cgImage: header).representation(using: .png, properties: [:]))
                let theme = dark ? "dark" : "light"
                try png.write(to: directory.appendingPathComponent("\(theme)-\(Int(width))-\(state).png"))
            }
            try await settle()
            for _ in 0..<100 where app.relay.titleState(for: row).supported != true || app.relay.titleState(for: row).generatedTitle == nil {
                try await Task.sleep(for: .milliseconds(20))
            }
            XCTAssertEqual(app.relay.titleState(for: row).supported, true)
            XCTAssertEqual(app.relay.titleState(for: row).generatedTitle, "Polish the session title editor")
            let resting = try titleText(in: host, diagnostics: diagnostic("resting-ocr"))
            let rename = try XCTUnwrap(resting["Rename title"])
            // Sessions › title: no back button, and no icon or provider line beside the title.
            XCTAssertNil(resting["Back to sessions"])
            try snapshot("resting")
            let beforeTitle = try XCTUnwrap(resting[title])
            XCTAssertLessThan(rename.minX - beforeTitle.maxX, 45, "Rename stays beside the visible session title")
            // The breadcrumb's › sits just left of the title, inside the
            // sample Vision's title box gives. Find it past "Sessions", then
            // measure the title's first glyph past it.
            let restingBitmap = try SessionRenderFixture.bitmap(for: host)
            var titleSample = beforeTitle
            if let parent = resting["Sessions"] {
                let separator = try leadingGlyphInk(restingBitmap, size: host.bounds.size,
                    near: CGRect(x: parent.maxX + 8, y: beforeTitle.minY, width: 1, height: beforeTitle.height))
                XCTAssertLessThan(separator.maxX, beforeTitle.minX + 4, "The › separator sits before the title")
                titleSample.origin.x = max(beforeTitle.minX, separator.maxX + 9)
            }
            let beforeInk = try leadingGlyphInk(restingBitmap, size: host.bounds.size, near: titleSample)
            clickTitleControl(CGPoint(x: rename.midX, y: rename.midY), window: window)
            try await settle()
            let field = try XCTUnwrap(window.firstResponder as? NSTextView)
            XCTAssertEqual(field.string, title)
            field.setSelectedRange(NSRange(location: 0, length: 0))
            var geometry: [String: Any] = [
                "native_first_character_window_rect": titleRect(window.convertFromScreen(
                    field.firstRect(forCharacterRange: NSRange(location: 0, length: 1), actualRange: nil))),
                "text_container_inset": ["width": field.textContainerInset.width, "height": field.textContainerInset.height],
                "field_bounds": titleRect(field.bounds), "field_frame": titleRect(field.frame),
                "field_visible_rect": titleRect(field.visibleRect),
                "text_container_origin": ["x": field.textContainerOrigin.x, "y": field.textContainerOrigin.y],
                "window_backing_scale": window.backingScaleFactor,
            ]
            if let container = field.textContainer { geometry["line_fragment_padding"] = container.lineFragmentPadding }
            try JSONSerialization.data(withJSONObject: geometry, options: [.prettyPrinted, .sortedKeys])
                .write(to: diagnostic("editing-native").appendingPathExtension("json"))
            let editing = try titleText(in: host, diagnostics: diagnostic("editing-ocr"))
            // Vision can include focus decoration in its box. Use the native
            // rect only to locate ink, with the same pixel measurement as the
            // resting label. Capture this before the later diagnostic frame.
            let nativeLine = window.convertFromScreen(field.firstRect(
                forCharacterRange: NSRange(location: 0, length: 1), actualRange: nil))
            let editingInk = try leadingGlyphInk(SessionRenderFixture.bitmap(for: host), size: host.bounds.size, near: nativeLine)
            try JSONSerialization.data(withJSONObject: ["resting": titleRect(beforeInk), "editing": titleRect(editingInk)],
                options: [.prettyPrinted, .sortedKeys]).write(to: diagnostic("ink-bounds").appendingPathExtension("json"))
            try snapshot("editing")
            if renderRoot != nil {
                // Preserve a later frame too: selection may scroll the native
                // field independently of the SwiftUI header's layout.
                try await Task.sleep(for: .milliseconds(300))
                host.layoutSubtreeIfNeeded()
                _ = try titleText(in: host, diagnostics: diagnostic("editing-later-ocr"))
            }
            XCTAssertEqual(editingInk.minX, beforeInk.minX, accuracy: 2)
            XCTAssertEqual(editingInk.midY, beforeInk.midY, accuracy: 3)
            let cancel = try XCTUnwrap(editing["Cancel"])
            clickTitleControl(CGPoint(x: cancel.midX, y: cancel.midY), window: window)
            try await settle()
            app.relay.connectionInterrupted()
            app.relay.connectionRecovered()
            for _ in 0..<100 where app.relay.titleState(for: row).supported != true || app.relay.titleState(for: row).generatedTitle == nil {
                try await Task.sleep(for: .milliseconds(20))
            }
            XCTAssertEqual(app.relay.titleState(for: row).supported, true,
                "A mounted session header reloads capability without hover")
            if width == 980 {
                app.selectedLocalSession = row.withTitle("A longer session title about polishing the native editor and preserving the subtitle position")
                try await settle()
                try snapshot("long-title")
                let labels = try titleText(in: host)
                XCTAssertNotNil(labels["Rename title"], "Long titles must leave the edit control visible")
            }
        }
        XCTAssertEqual(core.callCount("sessions.title.set"), 0)
        XCTAssertEqual(core.callCount("sessions.overview.request"), 0)
    }
}
