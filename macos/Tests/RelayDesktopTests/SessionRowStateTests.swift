import XCTest
@testable import RelayDesktop
import RelayDesktopCore

@MainActor final class SessionRowStateTests: XCTestCase {
    func testRowWithoutARunningSessionIsFinished() {
        let defaults = UserDefaults(suiteName: "session-row-state-\(UUID())")!
        let model = AppModel(manageSystemServices: false, defaults: defaults)
        let relay = RelayModel(client: CoreClient(socketPath: "/tmp/session-row-state-unused.sock"))
        let upload = UploadSession(included: false, isAgent: false, sessionId: "state", source: "codex", status: .notShared, title: "Row state")
        let row = LocalSessionRow.merge(uploads: [upload], sessions: [])[0]
        XCTAssertEqual(SessionRowIndex(model: model, relay: relay).activityStatus(for: row), "Finished")
    }

    func testActiveAntigravityChatShowsActiveInsteadOfFinished() {
        let defaults = UserDefaults(suiteName: "session-row-state-ag-\(UUID())")!
        let model = AppModel(manageSystemServices: false, defaults: defaults)
        let relay = RelayModel(client: CoreClient(socketPath: "/tmp/session-row-state-ag-unused.sock"))
        let uuid = "7f657d11-b145-477f-a76b-28408ec8cbb1"
        let upload = UploadSession(cwd: nil, included: true, isAgent: false, lastActivityMs: 200,
                                   sessionId: uuid, source: "antigravity", status: .uploading,
                                   title: "Fixing Antigravity Conversation Display")
        let live = LocalSession(directory: "/Users/dev/agentworkforce", host: "Antigravity", live: true,
                                project: "agentworkforce", running: true, suggestedName: "antigravity-agentworkforce",
                                target: Target(id: uuid, kind: .antigravity), title: "Fixing Antigravity Conversation Display")
        let rows = LocalSessionRow.merge(uploads: [upload], sessions: [live])
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(SessionRowIndex(model: model, relay: relay).activityStatus(for: rows[0]), "Active")
        XCTAssertEqual(rows[0].project, "agentworkforce")
    }

    // relay#2239: a session not seen running says why, with what to do next.
    func testNotRunningReasonNamesTheNextStep() {
        XCTAssertEqual(RelayModel.notRunningMessage(for: .codex),
                       "Agent Relay can't see this Codex chat running. Open it in Codex and try again.")
        XCTAssertEqual(RelayModel.notRunningMessage(for: .claudeTerminal),
                       "Agent Relay can't see this session running. Open it and try again.")
    }

    // relay#2239: a saved not-running reason clears once the session is seen
    // running; any other relay error stays.
    func testNotRunningReasonClearsOnceTheSessionRuns() {
        let reason = RelayModel.notRunningMessage(for: .codex)
        XCTAssertEqual(RelayModel.shownError(reason, kind: .codex, stillNotRunning: true), reason)
        XCTAssertNil(RelayModel.shownError(reason, kind: .codex, stillNotRunning: false))
        XCTAssertEqual(RelayModel.shownError("Could not register", kind: .codex, stillNotRunning: false),
                       "Could not register")
        XCTAssertNil(RelayModel.shownError(nil, kind: .codex, stillNotRunning: true))
    }
}
