import AppKit
import SwiftUI
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor final class SessionColumnLayoutTests: XCTestCase {
    func testGroupingUsesFullWidthNativeDropdownAndUpdatesSelection() async throws {
        var selection = "none"
        let host = NSHostingView(rootView: CloudSelect(title: "Group by", selection: Binding(
            get: { selection }, set: { selection = $0 }
        ), options: [("none", "None"), ("harness", "Harness"), ("project", "Project")]))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 340, height: 28),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.frame = NSRect(x: 0, y: 0, width: 340, height: 28)
        try await Task.sleep(for: .milliseconds(100))
        host.layoutSubtreeIfNeeded()
        func findDropdown(_ view: NSView) -> CloudDropdownButton? {
            (view as? CloudDropdownButton) ?? view.subviews.lazy.compactMap(findDropdown).first
        }
        let dropdown = try XCTUnwrap(findDropdown(host))
        XCTAssertTrue(dropdown.pullsDown)
        XCTAssertEqual(dropdown.preferredEdge, .minY)
        XCTAssertEqual(dropdown.bounds.width, 340, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(dropdown.menu).minimumWidth, dropdown.bounds.width, accuracy: 1)
        XCTAssertEqual(Array(dropdown.itemTitles.dropFirst()), ["None", "Harness", "Project"])
        XCTAssertEqual(dropdown.item(at: 0)?.title, "None")
        XCTAssertEqual(dropdown.item(at: 1)?.state, .on)
        dropdown.selectItem(at: 2)
        dropdown.sendAction(dropdown.action, to: dropdown.target)
        XCTAssertEqual(selection, "harness")
    }
}
