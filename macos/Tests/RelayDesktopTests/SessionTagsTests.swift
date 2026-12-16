import XCTest
import RelayDesktopCore

final class SessionTagsTests: XCTestCase {
    func testReadAndClearAreDistinct() throws {
        func request(_ tags: [String]?) throws -> [String: Any] {
            let params = SessionTagsParams(sessionId: "same", source: "codex", tags: tags)
            return try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(params)) as? [String: Any])
        }
        let read = try request(nil)
        XCTAssertNil(read["tags"])
        XCTAssertEqual(read["source"] as? String, "codex")
        XCTAssertEqual(read["session_id"] as? String, "same")
        XCTAssertEqual(try request([])["tags"] as? [String], [])
        XCTAssertEqual(try request(["release"])["tags"] as? [String], ["release"])
    }
}
