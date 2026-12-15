import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

final class OrchestratorEvidenceTests: XCTestCase {
    func testChatReaderContextUsesItsExplicitSessionAndBoundsVisibleLines() {
        let chat = row("chat-reader")
        let unrelatedSessionsSelection = row("unrelated-sessions-selection")
        let lines = (0..<100).map { index in
            LocalTranscriptEntry(id: String(index), kind: "text", role: "user", text: "visible-line-\(index) " + String(repeating: "x", count: 700), timestampMs: Int64(index), truncated: false)
        }
        let (scope, text) = OrchestratorEvidence.reader(chat, entries: lines)
        XCTAssertEqual(scope.kind, "Session")
        XCTAssertEqual(scope.reference, "session:codex:chat-reader")
        XCTAssertTrue(text.contains("chat-reader"))
        XCTAssertFalse(text.contains(unrelatedSessionsSelection.sessionID))
        XCTAssertFalse(text.contains("visible-line-59 "))
        XCTAssertTrue(text.contains("visible-line-60 "))
        XCTAssertLessThanOrEqual(text.count, 10_000)
    }
    func testOpenAgentRequiresAnExplicitCommandAndExactName() throws {
        let name = try XCTUnwrap(OrchestratorEvidence.openTarget("Open the agent license-busl-rollout-4"))
        XCTAssertNil(OrchestratorEvidence.openTarget("open agent foo and reply"))
        XCTAssertNil(OrchestratorEvidence.openTarget("how do I open @foo"))
        let title = "You are license-busl-rollout-4, spawned by emgrok"
        let rows = [row("one").withTitle(title), row("two").withTitle(title)]
        XCTAssertEqual(OrchestratorEvidence.matchingSessions(name, visible: rows, roster: []).count, 2)
        XCTAssertEqual(OrchestratorEvidence.matchingSessions(name, visible: [rows[0]], roster: []).first?.sessionID, "one")
        XCTAssertTrue(OrchestratorEvidence.matchingSessions("license", visible: rows, roster: []).isEmpty)
    }

    private func row(_ id: String) -> LocalSessionRow {
        LocalSessionRow.merge(uploads: [UploadSession(firstActivityMs: 946684800000, included: false, isAgent: false, lastActivityMs: 946685400000, sessionId: id, source: "codex", status: .notShared, title: id)], sessions: [])[0]
    }

    private func agent(_ kind: String, owner: String? = nil, session: String? = nil) -> RosterAgent {
        RosterAgent(description: "Description is not association proof", isSelf: false, kind: kind, liveness: .live, name: "same-name", ownerHash: owner, provider: "codex", sessionId: session, status: "active", where: .thisComputer)
    }

    func testTimeEvidenceHasAbsoluteTimestampsAndOnlyBoundedRows() {
        let text = OrchestratorEvidence.metadata((0...60).map { row(String(format: "visible-%02d", $0)) }, period: "This week", now: WorkGroupsTests.date("2000-01-01T01:00:00Z"))
        XCTAssertTrue(text.contains("Requested time filter: This week"))
        XCTAssertTrue(text.contains("updated_at=2000-01-01T00:10:00"))
        XCTAssertTrue(text.contains("visible-00"))
        XCTAssertFalse(text.contains("visible-60"))
        XCTAssertLessThanOrEqual(text.count, 10_000)
    }

    func testRosterContextRequiresQualifiedAssociationAndDoesNotInferFromNames() {
        let visible = [row("one"), row("two")]
        let verified = agent("agent", owner: "owner", session: "one")
        XCTAssertEqual(OrchestratorEvidence.rosterRows(verified, roster: [], visible: visible).map(\.id), ["codex:one"])
        XCTAssertTrue(OrchestratorEvidence.rosterRows(agent("agent", owner: "owner"), roster: [], visible: visible).isEmpty)
        XCTAssertEqual(OrchestratorEvidence.rosterRows(agent("human", owner: "owner"), roster: [verified], visible: visible).count, 1)
        XCTAssertTrue(OrchestratorEvidence.rosterRows(agent("human"), roster: [verified], visible: visible).isEmpty)
        XCTAssertTrue(OrchestratorEvidence.metadata([]).contains("No matching visible session evidence"))
    }

    func testTaskSummaryKeepsV2QualificationsAndExpires() throws {
        let now = WorkGroupsTests.date("2000-01-01T00:15:00Z")
        let groups = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-a-exact-labelled")], workspace: "example-workspace")
        let topic = WorkGroupTopic(groups[0], now: now)
        let valid = try XCTUnwrap(OrchestratorEvidence.task(topic, visible: [], now: now))
        XCTAssertFalse(valid.1.contains("Moving the pipeline buckets"))
        XCTAssertFalse(valid.1.contains("Approved"))
        let expired = try XCTUnwrap(OrchestratorEvidence.task(topic, visible: [], now: WorkGroupsTests.date("2000-01-03T00:00:00Z")))
        XCTAssertFalse(expired.0.title.contains("Bucket and worker"))
        XCTAssertFalse(expired.1.contains("Moving the pipeline buckets"))
        let revoked = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-c-revoked-member")], workspace: "example-workspace")
        XCTAssertFalse(try XCTUnwrap(OrchestratorEvidence.task(WorkGroupTopic(revoked[0], now: now), visible: [], now: now)).1.contains("Moving the pipeline buckets"))
    }
    func testTimeContextDoesNotSendOutsideThePeriodOrUnknownTimestamps() {
        let old = row("outside-period")
        let recent = LocalSessionRow.merge(uploads: [UploadSession(firstActivityMs: 978393599000, included: false, isAgent: false, lastActivityMs: 978393599000, sessionId: "inside-period", source: "codex", status: .notShared, title: "inside-period")], sessions: [])[0]
        let unknown = LocalSessionRow.merge(uploads: [UploadSession(included: false, isAgent: false, sessionId: "unknown-time", source: "codex", status: .notShared, title: "unknown-time")], sessions: [])[0]
        let text = OrchestratorEvidence.metadata([old, recent, unknown], period: "Today", now: WorkGroupsTests.date("2001-01-01T23:59:59Z"))
        XCTAssertTrue(text.contains("inside-period"))
        XCTAssertFalse(text.contains("outside-period"))
        XCTAssertFalse(text.contains("unknown-time"))
    }

}
