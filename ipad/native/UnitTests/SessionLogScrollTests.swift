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
    func testJumpButtonAppearsAwayFromBottomWithoutFlickering() {
        var policy = SessionLogFollowPolicy()
        policy.measured(distanceFromBottom: 5_000)
        XCTAssertFalse(policy.showsJump, "A followed log that grew is about to be pinned")
        policy.userScrolled(distanceFromBottom: 100)
        XCTAssertFalse(policy.showsJump, "A small scroll does not show it")
        policy.userScrolled(distanceFromBottom: 121)
        XCTAssertTrue(policy.showsJump)
        for distance: CGFloat in [119, 60, 121, 45] {
            policy.userScrolled(distanceFromBottom: distance)
            XCTAssertTrue(policy.showsJump, "Between the thresholds it keeps its state")
        }
        policy.userScrolled(distanceFromBottom: 44)
        XCTAssertFalse(policy.showsJump)
        XCTAssertTrue(policy.following)
        policy.userScrolled(distanceFromBottom: 100)
        policy.measured(distanceFromBottom: 400) // New rows, Show more or the keyboard.
        XCTAssertTrue(policy.showsJump)
        policy.measured(distanceFromBottom: 0) // Show less can bring the bottom to the reader.
        XCTAssertFalse(policy.showsJump)
        policy.userScrolled(distanceFromBottom: 900)
        policy.jumpToBottom()
        XCTAssertFalse(policy.showsJump)
        XCTAssertTrue(policy.following)
    }
    func testJumpReachesTheMovingBottomAndFollowsAgain() async throws {
        let (scroll, position, close) = try await log()
        defer { close() }
        XCTAssertFalse(position.showsJump)
        drag(scroll, to: 1_000)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertTrue(position.showsJump)
        position.scrollToBottom(animated: true)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(position.showsJump)
        scroll.contentSize.height += 400 // Rows measured on the way down.
        try await Task.sleep(for: .milliseconds(700))
        XCTAssertEqual(scroll.contentOffset.y, 2_900, accuracy: 1)
        scroll.contentSize.height += 300
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 3_200, accuracy: 1, "New rows are followed again")
        XCTAssertFalse(position.showsJump)
    }
    func testATouchStopsTheJump() async throws {
        let (scroll, position, close) = try await log()
        defer { close() }
        drag(scroll, to: 1_000)
        position.scrollToBottom(animated: true)
        drag(scroll, to: 1_600)
        try await Task.sleep(for: .milliseconds(700))
        XCTAssertEqual(scroll.contentOffset.y, 1_600, accuracy: 1)
        XCTAssertTrue(position.showsJump)
    }
    func testJumpWithoutAnimationAndAnotherSessionHidesTheButton() async throws {
        let (scroll, position, close) = try await log()
        defer { close() }
        drag(scroll, to: 1_000)
        position.scrollToBottom(animated: false)
        XCTAssertEqual(scroll.contentOffset.y, 2_500, accuracy: 1)
        drag(scroll, to: 1_000)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertTrue(position.showsJump)
        position.connect(try XCTUnwrap(scroll.subviews.first { $0.tag == 7 }), identity: "session-two")
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(position.showsJump)
    }
    private func drag(_ scroll: Scroll, to y: CGFloat) {
        scroll.personDragging = true
        scroll.contentOffset.y = y
        scroll.personDragging = false
    }
    /// A 3,000-point log in a 500-point window, opened at its bottom.
    private func log() async throws -> (Scroll, SessionLogScrollPosition, () -> Void) {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 500))
        let controller = UIViewController()
        window.rootViewController = controller
        window.isHidden = false
        let scroll = Scroll(frame: window.bounds)
        scroll.contentInsetAdjustmentBehavior = .never
        controller.view.addSubview(scroll)
        let probe = UIView(frame: .zero)
        probe.tag = 7
        scroll.addSubview(probe)
        let position = SessionLogScrollPosition()
        position.connect(probe, identity: "session-one")
        scroll.contentSize = CGSize(width: 300, height: 3_000)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(scroll.contentOffset.y, 2_500, accuracy: 1)
        return (scroll, position, { position.disconnect(); window.isHidden = true })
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
