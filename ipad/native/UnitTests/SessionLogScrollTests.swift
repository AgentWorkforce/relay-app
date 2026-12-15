import XCTest
import UIKit
@testable import AgentRelayiPad

@MainActor final class SessionLogScrollTests: XCTestCase {
    func testOnlyUserScrollChangesFollowingAndReturningToBottomResumesIt() {
        var policy = SessionLogFollowPolicy()
        XCTAssertTrue(policy.following)
        policy.userScrolled(distanceFromBottom: 15)
        XCTAssertTrue(policy.following)
        policy.userScrolled(distanceFromBottom: 300)
        XCTAssertFalse(policy.following)
        policy.userScrolled(distanceFromBottom: 0)
        XCTAssertTrue(policy.following)
        XCTAssertEqual(SessionLogFollowPolicy.bottom(height: 2_000, viewport: 500, top: 20, bottom: 30), 1_530)
        XCTAssertEqual(SessionLogFollowPolicy.bottom(height: 100, viewport: 500, top: 20, bottom: 30), -20)
    }
    private final class Scroll: UIScrollView {
        var personDragging = false
        override var isDragging: Bool { personDragging }
    }
    func testAsyncGrowthPinsButReadingAndPrependingPreserveTheSamePixel() async throws {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 500))
        let controller = UIViewController()
        window.rootViewController = controller
        window.isHidden = false
        defer { window.isHidden = true }
        let scroll = Scroll(frame: window.bounds)
        scroll.contentInsetAdjustmentBehavior = .never
        controller.view.addSubview(scroll)
        let probe = UIView(frame: .zero)
        scroll.addSubview(probe)
        let row = UIView(frame: CGRect(x: 0, y: 1_000, width: 300, height: 200))
        scroll.addSubview(row)
        let position = SessionLogScrollPosition()
        position.register(row, id: "kept-row")
        var automaticPages = 0
        position.connect(probe, identity: "session-one", loadEarlier: { automaticPages += 1 })
        defer { position.disconnect() }
        scroll.contentSize = CGSize(width: 300, height: 3_000)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 2_500, accuracy: 1)
        scroll.contentSize.height = 3_500
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 3_000, accuracy: 1)
        scroll.personDragging = true
        scroll.contentOffset.y = 1_025 // A partially visible row, not a top-aligned approximation.
        scroll.personDragging = false
        try await Task.sleep(for: .milliseconds(50))
        scroll.contentSize.height = 3_800 // Appending must leave an older reader alone.
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 1_025, accuracy: 1)
        position.beginPrepending()
        position.finishPrepending() // Network completion can precede the next SwiftUI layout.
        try await Task.sleep(for: .milliseconds(50))
        row.removeFromSuperview() // Lazy layout briefly recycles the anchored row.
        row.frame.origin.y += 800
        scroll.contentSize.height += 800
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 1_825, accuracy: 1)
        scroll.addSubview(row)
        position.register(row, id: "kept-row")
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(row.frame.minY - scroll.contentOffset.y, -25, accuracy: 1)
        XCTAssertEqual(automaticPages, 0, "Lazy layout and middle-of-log reading are not a top-page trigger")
        scroll.personDragging = true
        scroll.contentOffset.y = 10
        XCTAssertEqual(automaticPages, 1, "A person actually reaching the top still pages automatically")
        scroll.personDragging = true
        scroll.contentOffset.y = scroll.contentSize.height - scroll.bounds.height
        scroll.personDragging = false
        scroll.contentSize.height += 500
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, scroll.contentSize.height - scroll.bounds.height, accuracy: 1)
    }
}
