import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

final class SessionDetailsPresentationTests: XCTestCase {
    func testCorruptSavedWidthAndLargeDragsKeepConversationReachable() {
        for invalid in [0.0, 259, 481, .infinity, .nan] {
            XCTAssertEqual(SessionDetailsLayout.restoredWidth(invalid), 320)
        }
        XCTAssertEqual(SessionDetailsLayout.restoredWidth(415), 415)
        XCTAssertEqual(SessionDetailsLayout.resizedWidth(-100_000), 260)
        XCTAssertEqual(SessionDetailsLayout.resizedWidth(100_000), 480)
        XCTAssertEqual(SessionDetailsLayout.keyboardWidth(320, right: true, largeStep: false), 336)
        XCTAssertEqual(SessionDetailsLayout.keyboardWidth(320, right: false, largeStep: true), 272)
        XCTAssertEqual(SessionDetailsLayout.keyboardWidth(270, right: false, largeStep: true), 260)
        XCTAssertEqual(SessionDetailsLayout.keyboardWidth(470, right: true, largeStep: true), 480)
    }

    func testBlurCannotRenameAnotherSessionOrAReplacedAgent() {
        var edit = SessionAgentNameEdit(sessionKey: "codex:a", agentName: "worker", original: "worker")
        edit.draft = " @Review "
        XCTAssertEqual(edit.requestedName(sessionKey: "codex:a", agentName: "worker", busy: false), "review")
        XCTAssertNil(edit.requestedName(sessionKey: "codex:b", agentName: "worker", busy: false))
        XCTAssertNil(edit.requestedName(sessionKey: "codex:a", agentName: "replacement", busy: false))
        XCTAssertNil(edit.requestedName(sessionKey: "codex:a", agentName: "worker", busy: true))
        edit.draft = "worker"
        XCTAssertNil(edit.requestedName(sessionKey: "codex:a", agentName: "worker", busy: false))
    }

    @MainActor func testCompactFoldDoesNotOverwriteSavedWidePreference() throws {
        let core = FakeCore()
        defer { core.stop() }
        let suite = "session-details-\(UUID())"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let app = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                           manageSystemServices: false, defaults: defaults)
        XCTAssertTrue(app.showsSessionDetails)
        app.showsSessionDetails = false
        XCTAssertEqual(defaults.object(forKey: SessionDetailsLayout.openKey) as? Bool, false)
        app.layoutSessionDetails(narrow: true)
        app.showsSessionDetails = true
        app.layoutSessionDetails(narrow: false)
        XCTAssertFalse(app.showsSessionDetails)
        app.showsSessionDetails = true
        app.layoutSessionDetails(narrow: true)
        XCTAssertFalse(app.showsSessionDetails)
        app.layoutSessionDetails(narrow: false)
        XCTAssertTrue(app.showsSessionDetails)
        app.selectedLocalSession = LocalSessionRow.merge(uploads: [Fixture.uploadSession(source: "codex", sessionId: "a")], sessions: [])[0]
        app.selectedLocalSession = LocalSessionRow.merge(uploads: [Fixture.uploadSession(source: "codex", sessionId: "b")], sessions: [])[0]
        XCTAssertTrue(app.showsSessionDetails, "Changing sessions preserves the saved fold preference")
    }
}
