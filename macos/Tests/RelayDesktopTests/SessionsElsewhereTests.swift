import XCTest
@testable import RelayDesktopCore

final class SessionsElsewhereTests: XCTestCase {
    private func copy(omitted: Int) throws -> SessionContinued {
        let json = """
        {"session_id":"new","command":{"executable":"claude","args":["--resume","new"],"cwd":"/work/web"},
         "restored":5,"omitted":\(omitted),"unfinished_calls":0}
        """
        return try JSONDecoder().decode(SessionContinued.self, from: Data(json.utf8))
    }

    func testARowNamesTheSessionItsProjectAndItsAge() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        let session = SessionElsewhere(lastActiveMs: 1_000_000_000 - 7_200_000,
            project: "github.com/acme/web/", sessionId: "s", source: "claude")
        XCTAssertEqual(SessionsElsewhere.name(session), "Untitled session")
        XCTAssertEqual(SessionsElsewhere.detail(session, now: now), "web · 2 hours ago")
        XCTAssertEqual(SessionsElsewhere.detail(SessionElsewhere(sessionId: "s", source: "codex"), now: now), "")
    }

    func testTheOutcomeSaysWhatIsMissingAndHowToOpenItByHand() throws {
        XCTAssertEqual(SessionsElsewhere.outcome(try copy(omitted: 0)),
            "Copied to this computer. If it did not open, run claude --resume new in /work/web.")
        XCTAssertEqual(SessionsElsewhere.outcome(try copy(omitted: 1), failure: "No terminal."),
            "Copied to this computer. It starts at a later point: 1 earlier item was left out. No terminal. To open it, run claude --resume new in /work/web.")
        XCTAssertEqual(SessionsElsewhere.plan(try copy(omitted: 0)).action, .resume)
    }
}
