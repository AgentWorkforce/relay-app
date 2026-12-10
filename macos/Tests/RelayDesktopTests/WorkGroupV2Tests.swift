import Foundation
import XCTest
@testable import RelayDesktopCore

final class WorkGroupV2Tests: XCTestCase {
    private let now = WorkGroupsTests.date("2000-01-01T00:15:00Z")

    func testProductionLabelsRequireNegotiatedV2AndExpireWithoutMembershipChanges() throws {
        let value = try WorkGroupsTests.json("v2-a-exact-labelled")
        let answer = WorkGroupsAnswer(negotiatedContract: 2, outcome: .ok, pages: [value])
        let shown = try XCTUnwrap(WorkGroupTopic.topics(answer, workspace: "example-workspace", now: now))
        XCTAssertEqual(shown.first?.label, "Bucket and worker migration")
        XCTAssertTrue(shown.first?.generatedSummary.hasPrefix("Moving the pipeline buckets") == true)
        let expired = try XCTUnwrap(WorkGroupTopic.topics(answer, workspace: "example-workspace", now: WorkGroupsTests.date("2000-01-03T00:00:00Z")))
        XCTAssertEqual(expired.first?.label, WorkGroupsCopy.untitled)
        XCTAssertEqual(expired.first?.generatedSummary, "")
        XCTAssertEqual(shown.first?.members, expired.first?.members)
        guard case let .object(original) = value else { XCTFail("Expected a page object"); return }
        var off = original
        off["labels"] = .object(["state": .string("off")])
        let disabled = WorkGroupsAnswer(negotiatedContract: 2, outcome: .ok, pages: [.object(off)])
        let plain = try XCTUnwrap(WorkGroupTopic.topics(disabled, workspace: "example-workspace", now: now))
        XCTAssertEqual(plain.first?.label, WorkGroupsCopy.untitled)
        XCTAssertEqual(plain.first?.generatedSummary, "")
        XCTAssertEqual(plain.first?.members, shown.first?.members)
        XCTAssertNil(WorkGroupTopic.topics(answer, workspace: "another-workspace", now: now))
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(outcome: .ok, pages: [value]), workspace: "example-workspace", now: now))
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(negotiatedContract: 3, outcome: .ok, pages: [value]), workspace: "example-workspace", now: now))
        let semantic = WorkGroupsAnswer(negotiatedContract: 2, outcome: .ok, pages: [try WorkGroupsTests.json("v2-d-semantic-labelled")])
        let exact = try XCTUnwrap(WorkGroupTopic.topics(semantic, workspace: "example-workspace", now: now))
        XCTAssertFalse(exact.isEmpty)
        XCTAssertFalse(exact.contains { $0.id.hasPrefix("wg_semantic_") })
    }

    func testCanonicalLabelledExactGroupHasSeparateTitleAndSummary() throws {
        let page = try WorkGroupsTests.page("v2-a-exact-labelled")
        let groups = try WorkGroupsTraversal.groups([page], workspace: "example-workspace")
        let topic = WorkGroupTopic(try XCTUnwrap(groups.first), now: now, allowGeneratedLabels: true)
        XCTAssertEqual(topic.label, "Bucket and worker migration")
        XCTAssertTrue(topic.generatedSummary.hasPrefix("Moving the pipeline buckets"))
        XCTAssertEqual(topic.memberCount, 3)
        let expired = WorkGroupTopic(groups[0], now: WorkGroupsTests.date("2000-01-03T00:00:00Z"), allowGeneratedLabels: true)
        XCTAssertEqual(expired.label, WorkGroupsCopy.untitled)
        XCTAssertEqual(expired.generatedSummary, "")
        let cached = topic.refreshed(at: WorkGroupsTests.date("2000-01-03T00:00:00Z"))
        XCTAssertEqual(cached.label, expired.label)
        XCTAssertEqual(cached.generatedSummary, "")
        XCTAssertEqual(cached.members, topic.members)
    }

    func testLabelsCannotChangeCanonicalSemanticMembership() throws {
        let shared = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-d-semantic-shared")], workspace: "example-workspace")
        let labelled = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-d-semantic-labelled")], workspace: "example-workspace")
        XCTAssertEqual(shared.map(\.id), labelled.map(\.id))
        XCTAssertEqual(shared.map { Set($0.members.map(\.session)) }, labelled.map { Set($0.members.map(\.session)) })
        let semantic = try XCTUnwrap(labelled.first { $0.kind == "semantic" })
        let topic = WorkGroupTopic(semantic, now: now, allowGeneratedLabels: true)
        XCTAssertFalse(topic.generatedSummary.isEmpty)
        XCTAssertNotNil(topic.expiresAt)
        XCTAssertEqual(Set(semantic.members.map(\.session.sessionId)), ["session-a", "session-b"])
    }

    func testRevokedViewOmitsWholeSemanticGroupAndGeneratedExactLabel() throws {
        let reduced = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-e-semantic-reduced-visibility")], workspace: "example-workspace")
        XCTAssertFalse(reduced.contains { $0.kind == "semantic" })
        let revoked = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-c-revoked-member")], workspace: "example-workspace")
        let topic = WorkGroupTopic(try XCTUnwrap(revoked.first), now: now, allowGeneratedLabels: true)
        XCTAssertEqual(topic.label, "Storage migration")
        XCTAssertEqual(topic.generatedSummary, "")
        XCTAssertEqual(topic.memberCount, 2)
    }

    func testInconsistentMetadataAndMixedContractsAreRefusedWhole() throws {
        let page = try WorkGroupsTests.page("v2-a-exact-labelled")
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([page, WorkGroupsTests.page("page-two")], workspace: "example-workspace"))
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("shared/work-groups/v2-a-exact-labelled.json")
        let data = try Data(contentsOf: file)
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        var groups = try XCTUnwrap(object["groups"] as? [[String: Any]])
        groups[0]["generatedSummary"] = ["text": "Bucket and worker migration repeats the title"]
        object["groups"] = groups
        let bad = try WorkGroupsPage.decode(JSONSerialization.data(withJSONObject: object))
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([bad], workspace: "example-workspace"))
    }
    func testCanonicalContinuationAndPendingOwnAudienceLabels() throws {
        let first = try WorkGroupsTests.page("v2-i-continuation-page1")
        let second = try WorkGroupsTests.page("v2-i-continuation-page2")
        let groups = try WorkGroupsTraversal.groups([first, second], workspace: "example-workspace")
        XCTAssertEqual(groups.count, 52)
        XCTAssertEqual(groups.filter { $0.kind == "explicit" }.count, 51)
        let semantic = try XCTUnwrap(groups.first { $0.kind == "semantic" })
        let topic = WorkGroupTopic(semantic, now: WorkGroupsTests.date("2026-12-09T00:00:00Z"), allowGeneratedLabels: true)
        XCTAssertEqual(Set(semantic.members.map(\.session.sessionId)), ["session-a", "session-b"])
        XCTAssertEqual(topic.generatedSummary, "", "Labels off must not manufacture a summary")
        let pending = try WorkGroupsTraversal.groups([WorkGroupsTests.page("v2-d-semantic-labelled")], workspace: "example-workspace")
        let exact = try XCTUnwrap(pending.first { $0.kind == "explicit" })
        let fallback = WorkGroupTopic(exact, now: now, allowGeneratedLabels: true)
        XCTAssertEqual(fallback.label, "Rotate CI tokens")
        XCTAssertEqual(fallback.generatedSummary, "", "Absent own-audience output retains task title")
    }

    func testBetaIgnoresUnexpectedV2AndModelLabelsAndSemanticGroups() throws {
        let page = try WorkGroupsTests.page("v2-d-semantic-labelled")
        let groups = try WorkGroupsTraversal.groups([page], workspace: "example-workspace")
        let exact = try XCTUnwrap(groups.first { $0.kind == "explicit" })
        let topic = WorkGroupTopic(exact, now: now)
        XCTAssertTrue(topic.generatedSummary.isEmpty)
        XCTAssertFalse(WorkGroupTopic.list(groups).contains { $0.id.hasPrefix("semantic") })
        let labelled = try WorkGroupsTests.page("v2-a-exact-labelled")
        let plain = WorkGroupTopic(try XCTUnwrap(labelled.groups.first), now: now)
        XCTAssertEqual(plain.label, WorkGroupsCopy.untitled)
        XCTAssertEqual(plain.generatedSummary, "")
        let value = try WorkGroupsTests.json("v2-a-exact-labelled")
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(outcome: .ok, pages: [value]), workspace: "example-workspace"))
    }

}
