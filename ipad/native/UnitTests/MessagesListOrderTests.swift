import XCTest
@testable import AgentRelayiPad

final class MessagesListOrderTests: XCTestCase {
    /// A synthetic row: the minute of its newest message (rows are given
    /// newest first, as the server lists them) and its state.
    private struct Row: Equatable {
        let name: String
        let minute: Int
        var unread = false
        var pinned = false
    }

    private func order(_ rows: [Row]) -> [String] {
        MessagesListOrder.unreadFirst(rows, pinned: \.pinned, unread: \.unread).map(\.name)
    }

    func testUnreadFirstThenReadEachInTheGivenRecencyOrder() {
        let rows = [
            Row(name: "read-50", minute: 50),
            Row(name: "unread-40", minute: 40, unread: true),
            Row(name: "read-30", minute: 30),
            Row(name: "unread-20", minute: 20, unread: true),
            Row(name: "read-10", minute: 10),
        ]
        XCTAssertEqual(order(rows), ["unread-40", "unread-20", "read-50", "read-30", "read-10"])
        // Inside each group the newest stays first.
        let ordered = MessagesListOrder.unreadFirst(rows, unread: \.unread)
        XCTAssertEqual(ordered.filter(\.unread).map(\.minute), [40, 20])
        XCTAssertEqual(ordered.filter { !$0.unread }.map(\.minute), [50, 30, 10])
    }

    func testTiesKeepTheGivenOrder() {
        // Equal times and equal state: nothing is re-sorted by name or time.
        let rows = [
            Row(name: "zeta", minute: 30),
            Row(name: "beta", minute: 30, unread: true),
            Row(name: "alpha", minute: 30),
            Row(name: "omega", minute: 30, unread: true),
            Row(name: "gamma", minute: 30, unread: true),
        ]
        XCTAssertEqual(order(rows), ["beta", "omega", "gamma", "zeta", "alpha"])
        // A large input of equal keys keeps its order too.
        let many = (0..<200).map { Row(name: "row-\($0)", minute: 5, unread: $0 % 3 == 0) }
        XCTAssertEqual(order(many), many.filter(\.unread).map(\.name) + many.filter { !$0.unread }.map(\.name))
    }

    func testAllReadOrAllUnreadIsUnchanged() {
        let read = [Row(name: "a", minute: 3), Row(name: "b", minute: 2), Row(name: "c", minute: 1)]
        XCTAssertEqual(order(read), ["a", "b", "c"])
        let unread = read.map { Row(name: $0.name, minute: $0.minute, unread: true) }
        XCTAssertEqual(order(unread), ["a", "b", "c"])
    }

    func testPinnedStayFirstWithUnreadFirstInsideEachGroup() {
        let rows = [
            Row(name: "read-60", minute: 60),
            Row(name: "pinned-read-50", minute: 50, pinned: true),
            Row(name: "unread-40", minute: 40, unread: true),
            Row(name: "pinned-unread-30", minute: 30, unread: true, pinned: true),
            Row(name: "pinned-read-20", minute: 20, pinned: true),
            Row(name: "unread-10", minute: 10, unread: true),
            Row(name: "pinned-unread-5", minute: 5, unread: true, pinned: true),
        ]
        XCTAssertEqual(order(rows), [
            "pinned-unread-30", "pinned-unread-5",
            "pinned-read-50", "pinned-read-20",
            "unread-40", "unread-10",
            "read-60",
        ])
    }

    func testEmptyList() {
        XCTAssertEqual(order([]), [])
    }
}
