import Foundation
import XCTest
@testable import RelayDesktopCore

/// The pinned `session-intel-work-groups/1` goldens (relayhistory-pipeline
/// 60f8869f) and one synthetic page of hierarchy cases, from
/// `shared/work-groups/`. `gtk/src/models/work_groups.rs` tests the same files.
final class WorkGroupsTests: XCTestCase {
    static func page(_ name: String) throws -> WorkGroupsPage {
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("shared/work-groups/\(name).json")
        return try WorkGroupsPage.decode(Data(contentsOf: file))
    }

    static func date(_ text: String) -> Date { WorkTopicDates.parse(text)! }

    func testPageOneIsATopicWithItsSummaryStatePullRequestsAndOpenRequest() throws {
        let groups = try WorkGroupsTraversal.groups([Self.page("page-one")], workspace: "example-workspace")
        let topic = try XCTUnwrap(WorkGroupTopic.list(groups).first)
        XCTAssertEqual(topic.id, "explicit.example-task")
        XCTAssertEqual(topic.label, "Review the export changes")
        XCTAssertFalse(topic.suggested)
        XCTAssertEqual(topic.state, .open)
        XCTAssertEqual(topic.pullRequests.map(\.text), ["example/demo#7", "example/demo#11"])
        XCTAssertEqual(topic.openRequests, 1)
        XCTAssertEqual(WorkGroupsCopy.openRequests(topic.openRequests), "1 open request")
        XCTAssertEqual(WorkGroupsCopy.sessions(topic.memberCount), "3 sessions")
    }

    func testPageOneNestsOnlyTheSpawnAndLeavesTheOtherSessionsAsRoots() throws {
        let topic = WorkGroupTopic(try Self.page("page-one").groups[0])
        // a spawned child; delegation, peer, fork and unknown edges do not nest.
        XCTAssertEqual(topic.members.map(\.session.sessionId), ["example-a", "example-b"])
        XCTAssertEqual(topic.members[0].children.map(\.session.sessionId), ["example-child"])
        XCTAssertEqual(topic.members[1].children, [])
        XCTAssertEqual(topic.members.flatMap(\.flattened).count, 3)
    }

    func testPresenceShowsOnlyUntilItExpires() throws {
        let topic = WorkGroupTopic(try Self.page("page-one").groups[0])
        let b = topic.members[1]
        XCTAssertTrue(b.isPresent(at: Self.date("2000-01-01T00:01:00Z")))
        XCTAssertFalse(b.isPresent(at: Self.date("2000-01-01T00:02:00Z")))
        XCTAssertFalse(b.isPresent(at: Self.date("1999-12-31T23:59:59Z")))
        XCTAssertFalse(topic.members[0].isPresent(at: Self.date("2000-01-01T00:01:00Z")))
        XCTAssertEqual(topic.present(at: Self.date("2000-01-01T00:01:00Z")), 1)
        XCTAssertEqual(topic.present(at: Self.date("2000-01-01T00:02:00Z")), 0)
    }

    func testBothPagesAreOneTraversalAndFinishedWorkSortsLast() throws {
        let groups = try WorkGroupsTraversal.groups([Self.page("page-one"), Self.page("page-two")],
                                                    workspace: "example-workspace")
        let topics = WorkGroupTopic.list(groups)
        XCTAssertEqual(topics.map(\.id), ["explicit.example-task", "suggested.example-anchor"])
        let suggested = topics[1]
        XCTAssertTrue(suggested.suggested)
        XCTAssertEqual(suggested.label, "Document export behavior")
        XCTAssertEqual(suggested.state, .completed)
        XCTAssertEqual(suggested.openRequests, 1)
        XCTAssertEqual(suggested.pullRequests, [])
    }

    func testAfterRevocationTheHiddenSessionsAndTheirLinksAreGone() throws {
        let groups = try WorkGroupsTraversal.groups([Self.page("after-revocation")], workspace: "example-workspace")
        let topic = WorkGroupTopic(groups[0])
        XCTAssertEqual(topic.id, "explicit.example-task")
        XCTAssertEqual(topic.members.flatMap(\.flattened).map(\.session.sessionId), ["example-a"])
        XCTAssertEqual(topic.pullRequests.map(\.text), ["example/demo#7"])
        XCTAssertEqual(WorkGroupsCopy.sessions(topic.memberCount), "1 session")
    }

    func testHierarchyAllowsSeveralRootsAndSuppressesCyclesAndRepeats() throws {
        let page = try Self.page("hierarchy-cases")
        let topic = WorkGroupTopic(try XCTUnwrap(page.groups.first { $0.id == "explicit.hierarchy-cases" }))
        func shape(_ node: WorkGroupNode) -> String {
            node.children.isEmpty ? node.session.sessionId
                : "\(node.session.sessionId)(\(node.children.map(shape).joined(separator: ",")))"
        }
        // r1 and r2 are both roots; c2 sits under r1 only; the x/y cycle
        // starts at x and does not close; c1's self-spawn, the unresolved
        // spawn and the delegation and reports_to edges add nothing.
        XCTAssertEqual(topic.members.map(shape), ["r1(c1,c2)", "r2", "x(y)"])
        XCTAssertEqual(topic.members.flatMap(\.flattened).count, 6)
        XCTAssertEqual(topic.members[2].name, "synthetic session")
        XCTAssertEqual(topic.members[0].name, "Session r1")
    }

    func testTheOutlineIndentsEachSessionUnderItsSpawner() throws {
        let page = try Self.page("hierarchy-cases")
        let topic = WorkGroupTopic(try XCTUnwrap(page.groups.first { $0.id == "explicit.hierarchy-cases" }))
        XCTAssertEqual(topic.outline.map { "\($0.depth):\($0.node.session.sessionId)" },
                       ["0:r1", "1:c1", "1:c2", "0:r2", "0:x", "1:y"])
        XCTAssertEqual(Set(topic.outline.map(\.id)).count, topic.outline.count)
    }

    func testATopicsSearchReadsTheLabelAndPullRequests() throws {
        let topic = WorkGroupTopic(try Self.page("page-one").groups[0])
        XCTAssertTrue(topic.matches(""))
        XCTAssertTrue(topic.matches("  export "))
        XCTAssertTrue(topic.matches("DEMO#11"))
        XCTAssertFalse(topic.matches("demo#12"))
        // Session names are not searched: the list shows topics, not sessions.
        XCTAssertFalse(topic.matches("example-a"))
        XCTAssertEqual(WorkGroupsCopy.active(1), "1 active")
        XCTAssertEqual(WorkGroupsCopy.active(2), "2 active")
    }

    func testHierarchyCountsDistinctOpenRequestsAndPullRequests() throws {
        let page = try Self.page("hierarchy-cases")
        let topic = WorkGroupTopic(try XCTUnwrap(page.groups.first { $0.id == "explicit.hierarchy-cases" }))
        XCTAssertEqual(topic.label, WorkGroupsCopy.untitled)
        XCTAssertEqual(topic.state, .unknown)
        XCTAssertEqual(topic.openRequests, 2)
        XCTAssertEqual(topic.pullRequests.map(\.text), ["Example/Demo#3", "example/demo#4"])
    }

    func testHierarchyPresenceIsHalfOpen() throws {
        let page = try Self.page("hierarchy-cases")
        let topic = WorkGroupTopic(try XCTUnwrap(page.groups.first { $0.id == "explicit.hierarchy-cases" }))
        let asOf = Self.date(page.asOf)
        let nodes = Dictionary(uniqueKeysWithValues: topic.members.flatMap(\.flattened).map { ($0.session.sessionId, $0) })
        XCTAssertFalse(nodes["r1"]!.isPresent(at: asOf), "expires at asOf")
        XCTAssertFalse(nodes["c1"]!.isPresent(at: asOf), "observed after asOf")
        XCTAssertTrue(nodes["r2"]!.isPresent(at: asOf))
        XCTAssertEqual(topic.present(at: asOf), 1)
    }

    func testOpenRequestsFirstThenOpenThenFinished() throws {
        let topics = WorkGroupTopic.list(try Self.page("hierarchy-cases").groups)
        XCTAssertEqual(topics.map(\.id), ["explicit.hierarchy-cases", "suggested.b-open", "explicit.a-completed"])
    }

    func testATraversalThatBreaksTheContractIsRefusedWhole() throws {
        let one = try Self.page("page-one"), two = try Self.page("page-two")
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([one], workspace: "other")) {
            XCTAssertEqual($0 as? WorkGroupsTraversal.Invalid, .workspace)
        }
        // A page from another snapshot cannot continue this traversal.
        let reduced = try Self.page("after-revocation")
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([one, reduced], workspace: "example-workspace")) {
            XCTAssertEqual($0 as? WorkGroupsTraversal.Invalid, .snapshot)
        }
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([one, one], workspace: "example-workspace")) {
            XCTAssertEqual($0 as? WorkGroupsTraversal.Invalid, .repeatedGroup)
        }
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([], workspace: "example-workspace"))
        XCTAssertNoThrow(try WorkGroupsTraversal.groups([one, two], workspace: "example-workspace"))
    }

    func testAMemberCountThatDoesNotMatchIsRefused() throws {
        var json = try String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("shared/work-groups/page-one.json"), encoding: .utf8)
        json = json.replacingOccurrences(of: "\"memberCount\": 3", with: "\"memberCount\": 4")
        let page = try WorkGroupsPage.decode(Data(json.utf8))
        XCTAssertThrowsError(try WorkGroupsTraversal.groups([page], workspace: "example-workspace")) {
            XCTAssertEqual($0 as? WorkGroupsTraversal.Invalid, .memberCount)
        }
    }

    static func json(_ name: String) throws -> JSONValue {
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("shared/work-groups/\(name).json")
        return try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: file))
    }

    func testACoreAnswerBecomesTopicsOnlyWhenItIsOneTraversal() throws {
        let both = WorkGroupsAnswer(outcome: .ok, pages: [try Self.json("page-one"), try Self.json("page-two")])
        XCTAssertEqual(WorkGroupTopic.topics(both, workspace: "example-workspace")?.map(\.id),
                       ["explicit.example-task", "suggested.example-anchor"])
        XCTAssertNil(WorkGroupTopic.topics(both, workspace: "another-workspace"))
        let mixed = WorkGroupsAnswer(outcome: .ok, pages: [try Self.json("page-one"), try Self.json("after-revocation")])
        XCTAssertNil(WorkGroupTopic.topics(mixed, workspace: "example-workspace"))
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(outcome: .unavailable, pages: []), workspace: "example-workspace"))
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(outcome: .denied, pages: [try Self.json("page-two")]),
                                           workspace: "example-workspace"))
        XCTAssertNil(WorkGroupTopic.topics(WorkGroupsAnswer(outcome: .ok, pages: [.string("page")]),
                                           workspace: "example-workspace"))
    }

    func testTopicsComeFromWorkGroupsOnlyWhenTheyWereRead() throws {
        let topics = WorkGroupTopic.list(try Self.page("page-one").groups)
        XCTAssertEqual(TopicsSource(workGroups: topics), .workGroups(topics))
        XCTAssertEqual(TopicsSource(workGroups: topics).label, "From your sessions")
        XCTAssertEqual(TopicsSource(workGroups: nil), .skipProjects)
        XCTAssertEqual(TopicsSource(workGroups: nil).label, "Skip's projects")
        // An empty traversal is an answer: no topics, not Skip's projects.
        XCTAssertEqual(TopicsSource(workGroups: []), .workGroups([]))
    }

    /// A core without Skip (a site build) never falls back to Skip's
    /// projects, so Topics never asks for `chat.projects`.
    func testTopicsNeverFallBackToSkipWithoutSkip() throws {
        let topics = WorkGroupTopic.list(try Self.page("page-one").groups)
        XCTAssertEqual(TopicsSource(workGroups: topics, skipOffered: false), .workGroups(topics))
        XCTAssertEqual(TopicsSource(workGroups: nil, skipOffered: false), .workGroups([]))
        XCTAssertEqual(TopicsSource(workGroups: nil, skipOffered: false).label, "From your sessions")
    }
}
