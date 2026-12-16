import XCTest
import RelayDesktopCore

final class DirectThreadsTests: XCTestCase {
    func testRepliesKeepOrderAndMissingRootsRemainVisible() {
        func message(_ id: String, _ parent: String? = nil) -> DirectMessage {
            DirectMessage(id: id, mine: false, sender: "agent", text: "same", threadId: parent)
        }
        let threads = DirectThreads([message("a"), message("b", "a"), message("c", "missing"),
                                     message("b", "a"), message("d", "a"), message("e", "e")])
        XCTAssertEqual(threads.roots.map(\.id), ["a", "c", "e"])
        XCTAssertEqual(threads.replies["a"]?.map(\.id), ["b", "d"])
    }
}
