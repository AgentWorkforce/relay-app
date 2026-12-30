import XCTest
@testable import RelayDesktop
import RelayDesktopCore

@MainActor final class SessionRowStateTests: XCTestCase {
    private func fixture() -> (AppModel, RelayModel, LocalSessionRow) {
        let defaults = UserDefaults(suiteName: "session-row-state-\(UUID())")!
        let model = AppModel(manageSystemServices: false, defaults: defaults)
        let relay = RelayModel(client: CoreClient(socketPath: "/tmp/session-row-state-unused.sock"))
        let upload = UploadSession(included: false, isAgent: false, sessionId: "state", source: "codex", status: .notShared, title: "Row state")
        return (model, relay, LocalSessionRow.merge(uploads: [upload], sessions: [])[0])
    }

    private func row(_ state: SessionRowState, selected: Bool = false,
                     open: @escaping () -> Void = {}) -> LocalSessionTableRow {
        LocalSessionTableRow(state: state, columns: SessionColumnLayout(), selected: selected,
            actions: SessionRowActions(open: open, toggleSelected: {}, toggleRelay: {}, setHidden: { _ in }, openInCloud: { _ in }))
    }

    func testUnrelatedModelChangesKeepRowStateEqual() {
        let (model, relay, sessionRow) = fixture()
        let before = SessionRowIndex(model: model, relay: relay).state(for: sessionRow)
        model.sessionSearch = "unrelated"
        model.sessionColumns.setVisible(true, for: .model)
        XCTAssertEqual(SessionRowIndex(model: model, relay: relay).state(for: sessionRow), before)
    }

    func testRowStateResolvesUploadPresenceAndStatus() {
        let (model, relay, sessionRow) = fixture()
        let state = SessionRowIndex(model: model, relay: relay).state(for: sessionRow)
        XCTAssertEqual(state.upload?.id, sessionRow.id)
        XCTAssertEqual(state.uploadState, model.uploadState(for: sessionRow.upload!))
        XCTAssertEqual(state.presence, .off)
        XCTAssertFalse(state.canToggleRelay, "Without a running session there is nothing to put on the relay")
        XCTAssertNil(state.notRunningReason, "Without a local session there is nothing to explain")
        XCTAssertEqual(state.statusLabel, SessionStatus.unread, "Before the core's readings arrive nothing is known")
        model.applySessionLive([])
        let read = SessionRowIndex(model: model, relay: relay).state(for: sessionRow)
        XCTAssertEqual(read.statusLabel, "Finished", "The core reports every session that has not ended")
        XCTAssertEqual(read.attention, .finished)
    }

    func testLiveActivityLeadsARunningSessionsRow() {
        let (model, relay, _) = fixture()
        let target = Target(id: "live", kind: .grok)
        let session = Fixture.localSession(target: target, title: "Live", running: true)
        let sessionRow = LocalSessionRow.merge(uploads: [], sessions: [session])[0]
        func state() -> SessionRowState { SessionRowIndex(model: model, relay: relay).state(for: sessionRow) }
        XCTAssertEqual(state().statusLabel, SessionStatus.unread, "The app does not judge activity itself")
        XCTAssertEqual(state().attention, .idle)
        XCTAssertNil(state().summary)

        let revision = model.sessionSearchMetadataRevision
        model.applySessionLive([SessionLiveActivity(detail: "run_terminal_command", state: .waitingForYou, target: target)])
        XCTAssertEqual(state().attention, .needsYou)
        XCTAssertEqual(state().summary, "Waiting for you: run_terminal_command")
        XCTAssertNotEqual(model.sessionSearchMetadataRevision, revision)

        let waiting = model.sessionSearchMetadataRevision
        model.applySessionLive([SessionLiveActivity(asOfMs: 7, detail: "run_terminal_command", facts: .null, state: .waitingForYou, target: target)])
        XCTAssertEqual(model.sessionSearchMetadataRevision, waiting, "A newer time alone redraws nothing")

        model.applySessionLive([SessionLiveActivity(detail: "Bash", state: .tool, target: target)])
        XCTAssertEqual(state().attention, .working)
        XCTAssertEqual(state().statusLabel, "Running Bash")
        XCTAssertEqual(state().summary, "Running Bash")
        // A harness with no turn record: the core says only that it runs.
        model.applySessionLive([SessionLiveActivity(state: .running, target: target)])
        XCTAssertEqual(state().statusLabel, "Running")
        XCTAssertEqual(state().attention, .working)
        XCTAssertNil(state().summary)
        model.applySessionLive([SessionLiveActivity(state: .idle, target: target)])
        XCTAssertEqual(state().statusLabel, "Idle")
        XCTAssertEqual(state().attention, .idle)
        XCTAssertNil(state().summary)
        model.applySessionLive([SessionLiveActivity(lifecycle: SessionLifecycle(archived: true), state: .idle, target: target)])
        XCTAssertEqual(state().statusLabel, "Archived")
        XCTAssertEqual(state().attention, .finished)

        // The core reports every session that has not ended: no reading is one that has.
        model.applySessionLive([])
        XCTAssertEqual(state().statusLabel, "Finished")
        XCTAssertEqual(state().attention, .finished)
    }

    func testAHistoryOnlySessionTakesItsHarnesssReadingByRowKey() {
        let (model, relay, _) = fixture()
        // An Antigravity conversation: session history has it, the core lists no running session for it.
        let upload = Fixture.uploadSession(source: "antigravity", sessionId: "root:abc:conv", title: "Conversation")
        let sessionRow = LocalSessionRow.merge(uploads: [upload], sessions: [])[0]
        func state() -> SessionRowState { SessionRowIndex(model: model, relay: relay).state(for: sessionRow) }
        func reading(_ state: SessionActivityState, _ detail: String? = nil) -> SessionHistoryActivity {
            SessionHistoryActivity(detail: detail, sessionId: "root:abc:conv", source: "antigravity", state: state)
        }
        model.applySessionLive([])
        XCTAssertEqual(state().statusLabel, "Finished")

        let revision = model.sessionSearchMetadataRevision
        model.applySessionLive([], history: [reading(.waitingForYou, "run_command")])
        XCTAssertNotEqual(model.sessionSearchMetadataRevision, revision)
        XCTAssertEqual(state().statusLabel, "Waiting for you")
        XCTAssertEqual(state().attention, .needsYou)
        XCTAssertEqual(state().summary, "Waiting for you: run_command")

        model.applySessionLive([], history: [reading(.tool, "edit_file")])
        XCTAssertEqual(state().attention, .working)
        XCTAssertEqual(state().summary, "Running edit_file")
        model.applySessionLive([], history: [reading(.thinking)])
        XCTAssertEqual(state().attention, .working)

        // The row says what the core says: idle at its prompt, or ended.
        model.applySessionLive([], history: [reading(.idle)])
        XCTAssertEqual(state().statusLabel, "Idle")
        XCTAssertEqual(state().attention, .idle)
        XCTAssertNil(state().summary)
        model.applySessionLive([], history: [reading(.ended)])
        XCTAssertEqual(state().statusLabel, "Finished")
        XCTAssertEqual(state().attention, .finished)
        XCTAssertNil(state().summary)
        // A reading for another session's key is not this row's; an older core sends none.
        model.applySessionLive([], history: [SessionHistoryActivity(sessionId: "other", source: "antigravity", state: .tool)])
        XCTAssertEqual(state().statusLabel, "Finished")
        let cleared = model.sessionSearchMetadataRevision
        model.applySessionLive([])
        XCTAssertTrue(model.sessionLiveByKey.isEmpty)
        XCTAssertNotEqual(model.sessionSearchMetadataRevision, cleared)
    }

    func testARunningSessionsOwnReadingOutranksItsHistoryKeys() {
        let (model, relay, _) = fixture()
        let target = Target(id: "live", kind: .grok)
        let sessionRow = LocalSessionRow.merge(uploads: [], sessions: [Fixture.localSession(target: target, title: "Live", running: true)])[0]
        func state() -> SessionRowState { SessionRowIndex(model: model, relay: relay).state(for: sessionRow) }
        let byKey = SessionHistoryActivity(detail: "old", sessionId: "live", source: "grok", state: .waitingForYou)
        XCTAssertEqual(sessionRow.id, "grok:live")
        model.applySessionLive([SessionLiveActivity(detail: "Bash", state: .tool, target: target)], history: [byKey])
        XCTAssertEqual(state().summary, "Running Bash")
        // The core merges what it reads for a running session into that
        // session's reading; the app does not choose between the two.
        model.applySessionLive([SessionLiveActivity(state: .running, target: target)], history: [byKey])
        XCTAssertEqual(state().statusLabel, "Running")
        XCTAssertNil(state().summary)
    }

    func testRunningAntigravityChatShowsRunningInsteadOfFinished() {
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
        model.applySessionLive([SessionLiveActivity(state: .running, target: live.target)])
        let state = SessionRowIndex(model: model, relay: relay).state(for: rows[0])
        XCTAssertEqual(state.statusLabel, "Running")
        XCTAssertEqual(state.attention, .working)
        XCTAssertEqual(state.row.project, "agentworkforce")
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

    func testRowsRedrawOnlyForTheirOwnValues() {
        let (model, relay, sessionRow) = fixture()
        let state = SessionRowIndex(model: model, relay: relay).state(for: sessionRow)
        XCTAssertEqual(row(state, open: {}), row(state, open: { _ = 1 }), "Handlers do not redraw a row")
        XCTAssertNotEqual(row(state), row(state, selected: true))
    }
}
