import XCTest
@testable import RelayDesktopCore

/// How the session query's pages join; `gtk/src/models/session_query_pages.rs`
/// pins the same joins.
final class SessionQueryPagesTests: XCTestCase {
    private func upload(_ id: String, _ title: String) throws -> UploadSession {
        try JSONDecoder().decode(UploadSession.self, from: JSONSerialization.data(withJSONObject: [
            "source": "codex", "session_id": id, "title": title, "is_agent": false, "included": false, "status": "not_shared",
        ]))
    }

    private func local(_ id: String, _ title: String) throws -> LocalSession {
        try JSONDecoder().decode(LocalSession.self, from: JSONSerialization.data(withJSONObject: [
            "target": ["kind": "codex", "id": id], "title": title, "live": true, "registration": NSNull(), "suggested_name": "session",
        ] as [String: Any]))
    }

    func testAnOlderPageGoesBelowThePagesKept() throws {
        let all = SessionQueryPages.extended(
            uploads: [try upload("b", "Recent, earlier"), try upload("c", "Old")], local: [try local("c", "Old")], archived: ["codex:c"],
            keptUploads: [try upload("a", "Newest"), try upload("b", "Recent")], keptLocal: [try local("a", "Newest")], keptArchived: ["codex:a"])
        XCTAssertEqual(all.uploads.map(\.title), ["Newest", "Recent", "Old"])
        XCTAssertEqual(all.local.map(\.title), ["Newest", "Old"])
        XCTAssertEqual(all.archived, ["codex:a", "codex:c"])
    }

    func testTheFirstPageReadAgainKeepsTheOlderPages() throws {
        // A new chat pushed "Recent" off the first page; "Newest" is no
        // longer archived and "Old" still is.
        let all = SessionQueryPages.refreshed(
            uploads: [try upload("n", "Brand new"), try upload("a", "Newest, renamed")], local: [], archived: [],
            keptUploads: [try upload("a", "Newest"), try upload("b", "Recent"), try upload("c", "Old")],
            keptLocal: [try local("c", "Old")], keptArchived: ["codex:a", "codex:c"])
        XCTAssertEqual(all.uploads.map(\.title), ["Brand new", "Newest, renamed", "Recent", "Old"])
        XCTAssertEqual(all.local.map(\.title), ["Old"])
        XCTAssertEqual(all.archived, ["codex:c"])
    }

    func testAPageWithoutArchiveKeysKeepsThoseKnown() throws {
        let all = SessionQueryPages.extended(uploads: [try upload("c", "Old")], local: [], archived: nil,
                                             keptUploads: [try upload("a", "Newest")], keptLocal: [], keptArchived: ["codex:a"])
        XCTAssertEqual(all.archived, ["codex:a"])
    }
}
