import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop

@MainActor
final class AgentRelayPrimaryButtonTests: XCTestCase {
    func testBrandTailIsOnlyAtBottomLeft() {
        let path = AgentRelayButtonShape().path(in: CGRect(x: 0, y: 0, width: 180, height: 32))
        XCTAssertTrue(path.contains(CGPoint(x: 2, y: 30)))
        XCTAssertFalse(path.contains(CGPoint(x: 2, y: 2)))
        XCTAssertFalse(path.contains(CGPoint(x: 178, y: 2)))
        XCTAssertFalse(path.contains(CGPoint(x: 178, y: 30)))
    }

    func testRenderedPrimaryIsInkInBothThemesAndBrandStaysBlue() throws {
        for (scheme, brand, expected) in [(ColorScheme.light, false, (0x20, 0x28, 0x2e)), (.dark, false, (0xed, 0xf4, 0xfb)),
                                          (.light, true, (45, 106, 156)), (.dark, true, (45, 106, 156))] {
            // ImageRenderer initializes Metal, which can abort on Intel CI VMs.
            // Use the same AppKit capture path as the other native UI fixtures.
            let host = NSHostingView(rootView:
                Button("Save current view") {}
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 32, expands: true, brand: brand))
                    .frame(width: 180)
                    .environment(\.colorScheme, scheme)
            )
            host.frame = NSRect(x: 0, y: 0, width: 180, height: 32)
            host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
            host.layoutSubtreeIfNeeded()
            let bitmap = try SessionRenderFixture.bitmap(for: host)
            // SessionRenderFixture captures at 2x resolution.
            let fill = try XCTUnwrap(bitmap.colorAt(x: 24, y: 32))
            XCTAssertEqual(fill.redComponent, Double(expected.0) / 255, accuracy: 0.01, "\(scheme) brand: \(brand)")
            XCTAssertEqual(fill.greenComponent, Double(expected.1) / 255, accuracy: 0.01, "\(scheme) brand: \(brand)")
            XCTAssertEqual(fill.blueComponent, Double(expected.2) / 255, accuracy: 0.01, "\(scheme) brand: \(brand)")
            if let directory = ProcessInfo.processInfo.environment["BUTTON_RENDER_DIR"] {
                let data = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
                try data.write(to: URL(fileURLWithPath: directory).appendingPathComponent("agent-relay-button-\(scheme)\(brand ? "-brand" : "").png"))
            }
        }
    }
}
