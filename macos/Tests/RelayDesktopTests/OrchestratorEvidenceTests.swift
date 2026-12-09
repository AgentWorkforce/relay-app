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
    private func row(_ id: String) -> LocalSessionRow {
        LocalSessionRow.merge(uploads: [UploadSession(firstActivityMs: 946684800000, included: false, isAgent: false, lastActivityMs: 946685400000, sessionId: id, source: "codex", status: .notShared, title: id)], sessions: [])[0]
    }

    private func agent(_ kind: String, owner: String? = nil, session: String? = nil) -> RosterAgent {
        RosterAgent(description: "Description is not association proof", isSelf: false, kind: kind, liveness: .live, name: "same-name", ownerHash: owner, provider: "codex", sessionId: session, status: "active", where: .thisComputer)
    }

    func testTimeEvidenceHasAbsoluteTimestampsAndOnlyBoundedRows() {
        let text = OrchestratorEvidence.metadata((0...60).map { row(String(format: "visible-%02d", $0)) }, period: "This week")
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
        XCTAssertTrue(valid.1.contains("Moving the pipeline buckets"))
        let expired = try XCTUnwrap(OrchestratorEvidence.task(topic, visible: [], now: WorkGroupsTests.date("2000-01-03T00:00:00Z")))
        XCTAssertFalse(expired.0.title.contains("Bucket and worker"))
        XCTAssertFalse(expired.1.contains("Moving the pipeline buckets"))
        let revoked = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-c-revoked-member")], workspace: "example-workspace")
        XCTAssertFalse(try XCTUnwrap(OrchestratorEvidence.task(WorkGroupTopic(revoked[0], now: now), visible: [], now: now)).1.contains("Moving the pipeline buckets"))
    }
}
