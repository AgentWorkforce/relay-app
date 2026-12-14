import XCTest
@testable import AgentRelayiPad

@MainActor
final class SessionWorkGroupsTests: XCTestCase {
    private let workspace = "example-workspace"

    func testReadsSharedFixturesAsOneSnapshot() async throws {
        let first = try fixture("page-one")
        let second = try fixture("page-two")
        var cursors: [String?] = []
        let result = try await SessionWorkGroupsReader.read(workspaceID: workspace) { cursor in
            cursors.append(cursor)
            return cursor == nil ? first : second
        }
        guard case .groups(let groups) = result else { return XCTFail("Expected both pages") }
        XCTAssertEqual(cursors, [nil, "synthetic-continuation"])
        XCTAssertEqual(groups.map(\.id), ["explicit.example-task", "suggested.example-anchor"])
        XCTAssertEqual(groups[0].members.map(\.session.sessionId), ["example-a", "example-b", "example-child"])
    }

    func testStaleCursorRestartsAndDropsAbandonedSnapshot() async throws {
        let abandoned = try fixture("page-one")
        let latest = try fixture("page-two", replacing: ["snapshotId": "new-snapshot"])
        var cursors: [String?] = []
        let result = try await SessionWorkGroupsReader.read(workspaceID: workspace) { cursor in
            cursors.append(cursor)
            switch cursors.count {
            case 1: return abandoned
            case 2: throw SessionWorkGroupsReader.PageError.staleCursor
            default: return latest
            }
        }
        guard case .groups(let groups) = result else { return XCTFail("Expected restarted snapshot") }
        XCTAssertEqual(cursors, [nil, "synthetic-continuation", nil])
        XCTAssertEqual(groups.map(\.id), ["suggested.example-anchor"])
    }

    func testUnavailableContinuationAndSecondStaleCursorReturnNoGroups() async throws {
        let first = try fixture("page-one")
        for failure in [SessionWorkGroupsReader.PageError.unavailable, .staleCursor] {
            var reads = 0
            let result = try await SessionWorkGroupsReader.read(workspaceID: workspace) { cursor in
                reads += 1
                guard cursor == nil else { throw failure }
                return first
            }
            guard case .unavailable = result else { return XCTFail("A failed continuation must discard the first page") }
            XCTAssertEqual(reads, failure == .unavailable ? 2 : 4)
        }
    }

    func testRejectsCrossWorkspaceAndMixedSnapshotPages() async throws {
        let first = try fixture("page-one")
        for changes in [["workspace": "different-workspace"], ["snapshotId": "different-snapshot"]] {
            let second = try fixture("page-two", replacing: changes)
            do {
                _ = try await SessionWorkGroupsReader.read(workspaceID: workspace) { cursor in
                    cursor == nil ? first : second
                }
                XCTFail("Expected the entire traversal to be rejected")
            } catch is SessionWorkGroupsReader.InconsistentSnapshot {}
        }
    }

    func testEncodesOpaqueCursorWithoutFormInterpretation() {
        let path = SessionWorkGroupsReader.path(workspaceID: workspace, cursor: "a+b/c=&%?")
        XCTAssertEqual(path, "/workspaces/example-workspace/session-intel/work-groups?cursor=a%2Bb%2Fc%3D%26%25%3F")
    }

    func testEmptySnapshotAndDeniedReadRemainDistinct() async throws {
        let empty = SessionWorkGroupsPage(contract: SessionWorkGroupsPage.version, workspace: workspace,
                                          snapshotId: "empty", asOf: "2000-01-01T00:00:00Z", groups: [], nextCursor: nil)
        let result = try await SessionWorkGroupsReader.read(workspaceID: workspace) { _ in empty }
        guard case .groups(let groups) = result else { return XCTFail("A valid empty snapshot is available") }
        XCTAssertTrue(groups.isEmpty)

        let denied = try await SessionWorkGroupsReader.read(workspaceID: workspace) { _ in
            throw SessionWorkGroupsReader.PageError.denied
        }
        guard case .denied = denied else { return XCTFail("Expected a denied workspace") }
    }

    func testUnsupportedGroupingUsesDateEvenAfterInitiativeWasSelected() {
        for requested: AlphaSessionsList.Grouping? in [nil, .initiative, .date] {
            XCTAssertEqual(AlphaSessionsList.grouping(requested: requested, initiativesAvailable: false), .date)
        }
        XCTAssertEqual(AlphaSessionsList.grouping(requested: nil, initiativesAvailable: true), .initiative)
        XCTAssertEqual(AlphaSessionsList.grouping(requested: .date, initiativesAvailable: true), .date)
    }

    func testEndpointAvailabilityAndAuthFailuresRemainDistinct() {
        for status in [404, 405, 501] {
            XCTAssertEqual(SessionWorkGroupsReader.PageError.forHTTPStatus(status), .unavailable)
        }
        for status in [401, 403] {
            XCTAssertEqual(SessionWorkGroupsReader.PageError.forHTTPStatus(status), .denied)
        }
        XCTAssertEqual(SessionWorkGroupsReader.PageError.forHTTPStatus(409), .staleCursor)
        XCTAssertNil(SessionWorkGroupsReader.PageError.forHTTPStatus(500))
        XCTAssertNil(SessionWorkGroupsReader.PageError.forHTTPStatus(nil))
    }

    func testAgentMentionsMatchPrefixesSubstringsAndCaseAcrossMachines() {
        let now = Date()
        let target = rosterEntry("fix-owner-approval-attest", machine: "remote-mini", now: now)
        let other = rosterEntry("builder", machine: "local-mini", title: "fix-owner review", now: now)
        let list = AlphaSessionsList(groups: [], roster: [target, other], now: now)
        for grouping in AlphaSessionsList.Grouping.allCases {
            for query in ["@fix-owner", "@FIX-OWNER", "@approval-attest", "  @OWNER-APPROVAL  "] {
                let rows = list.sections(grouping: grouping, show: .all, machine: "", query: query).flatMap(\.rows)
                XCTAssertEqual(rows.map(\.agentName), [target.agent.name], query)
                XCTAssertEqual(rows.first?.agent?.address, "fix-owner-approval-attest@remote-mini")
            }
        }
        XCTAssertEqual(list.sections(grouping: .date, show: .all, machine: "", query: "fix-owner").flatMap(\.rows).count, 2)
        XCTAssertEqual(list.sections(grouping: .date, show: .all, machine: "", query: "@").flatMap(\.rows).count, 2)
    }

    func testMentionSearchStillHonorsExplicitMachineAndStateFilters() {
        let now = Date()
        let target = rosterEntry("fix-owner-approval-attest", machine: "remote-mini", now: now)
        let list = AlphaSessionsList(groups: [], roster: [target], now: now)
        XCTAssertEqual(list.sections(grouping: .date, show: .all, machine: "remote-mini", query: "@fix-owner").flatMap(\.rows).count, 1)
        XCTAssertTrue(list.sections(grouping: .date, show: .all, machine: "local-mini", query: "@fix-owner").isEmpty)
        XCTAssertTrue(list.sections(grouping: .date, show: .unread, machine: "", query: "@fix-owner").isEmpty)
        XCTAssertTrue(list.sections(grouping: .date, show: .all, machine: "", query: "@remote-mini").isEmpty)
    }

    func testHistoricalAgentMentionsDoNotInventMessagingRoutes() {
        let member = SessionWorkGroup.Member(session: .init(source: "codex", sessionId: "historical-session"),
            displayName: "fix-owner-approval-attest", registrationRef: nil, presence: nil, lifecycle: "ended",
            outcome: "succeeded", humanDecision: "unknown", membershipEvidence: [])
        let group = SessionWorkGroup(id: "past", summary: "Owner Inbox", memberCount: 1, members: [member], decisions: [])
        let list = AlphaSessionsList(groups: [group], roster: [], now: Date())
        let rows = list.sections(grouping: .date, show: .all, machine: "", query: "@FIX-OWNER").flatMap(\.rows)
        XCTAssertEqual(rows.count, 1)
        XCTAssertNil(rows.first?.agent)
        XCTAssertEqual(rows.first?.routeKey, .recorded(member.session))
    }

    func testWorkGroupsRequestUsesOnlyTheSelectedWorkspace() {
        let selectedWorkspace = "00000000-0000-4000-8000-000000000001"
        XCTAssertEqual(SessionWorkGroupsReader.path(workspaceID: selectedWorkspace, cursor: nil),
                       "/workspaces/\(selectedWorkspace)/session-intel/work-groups")
    }

    func testInitiativeStatusDateDeduplicationAndPresenceExpiry() throws {
        let groups = try fixture("page-one").groups + fixture("page-two").groups
        let active = try Date.ISO8601FormatStyle().parse("2000-01-01T00:01:00Z")
        let list = AlphaSessionsList(groups: groups, roster: [], now: active)
        let initiatives = list.sections(grouping: .initiative, show: .all, machine: "", query: "")
        XCTAssertEqual(initiatives.map(\.needsYou), [1, 1])
        XCTAssertEqual(initiatives.map(\.working), [1, 0])
        XCTAssertEqual(initiatives[0].rows.map(\.state), [.needsYou, .working, .unknown])
        let date = list.sections(grouping: .date, show: .needsYou, machine: "", query: "")
        XCTAssertEqual(date.flatMap(\.rows).count, 1)

        let expired = AlphaSessionsList(groups: groups, roster: [], now: active.addingTimeInterval(60))
        XCTAssertTrue(expired.sections(grouping: .initiative, show: .working, machine: "", query: "").isEmpty)
    }

    func testOnlyAnExactRosterIdentityAddsChatMachineAndUnreadState() throws {
        let member = SessionWorkGroup.Member(session: .init(source: "codex", sessionId: "shared-id"),
                                             displayName: "duplicate", registrationRef: "registration-a",
                                             presence: nil, lifecycle: "running", outcome: "unknown",
                                             humanDecision: "unknown", membershipEvidence: [])
        let group = SessionWorkGroup(id: "group", summary: "Improve mobile search", memberCount: 1, members: [member], decisions: [])
        let now = Date()
        func entry(id: String, provider: String, machine: String, unread: Bool) -> AlphaSessionsList.RosterEntry {
            let agent = RelayAgent(relay: [
                "id": id, "name": "duplicate", "address": "duplicate@\(machine)", "status": "active",
                "metadata": ["session_id": "shared-id", "cli": provider, "host": machine, "session_title": "Tune search"],
            ])
            return AlphaSessionsList.RosterEntry(agent: agent, model: AgentRowModel(agent: agent, loaded: .init(unread: unread)),
                                                cli: provider, lastActivity: now)
        }
        let match = entry(id: "registration-a", provider: "codex", machine: "Laptop", unread: true)
        let wrongRegistration = entry(id: "registration-b", provider: "codex", machine: "Desktop", unread: true)
        let otherProvider = entry(id: "registration-a", provider: "grok", machine: "Cloud", unread: true)
        let list = AlphaSessionsList(groups: [group], roster: [match, wrongRegistration, otherProvider], now: now)
        let sections = list.sections(grouping: .initiative, show: .unread, machine: "Laptop", query: "mobile search")
        XCTAssertEqual(sections.count, 1)
        XCTAssertEqual(sections.first?.rows.first?.agent?.address, "duplicate@Laptop")
        XCTAssertEqual(sections.first?.rows.first?.title, "Tune search")
        XCTAssertEqual(sections.first?.rows.first?.agentName, "duplicate")

        let unbound = AlphaSessionsList(groups: [group], roster: [wrongRegistration, otherProvider], now: now)
        let initiative = unbound.sections(grouping: .initiative, show: .all, machine: "", query: "mobile search").first
        XCTAssertNil(initiative?.rows.first?.agent)
        XCTAssertEqual(initiative?.rows.first?.unread, false)
    }

    private func rosterEntry(_ name: String, machine: String, title: String = "Session", now: Date) -> AlphaSessionsList.RosterEntry {
        let agent = RelayAgent(relay: ["id": "registration-\(name)", "name": name, "address": "\(name)@\(machine)",
            "status": "active", "metadata": ["session_id": "session-\(name)", "cli": "codex", "host": machine,
                                              "session_title": title]])
        return .init(agent: agent, model: AgentRowModel(agent: agent), cli: "Codex", lastActivity: now)
    }

    private func fixture(_ name: String, replacing fields: [String: String] = [:]) throws -> SessionWorkGroupsPage {
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: name, withExtension: "json"))
        let data = try Data(contentsOf: url)
        if fields.isEmpty { return try SessionWorkGroupsPage.decode(data) }
        var json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        for (key, value) in fields { json[key] = value }
        return try SessionWorkGroupsPage.decode(JSONSerialization.data(withJSONObject: json))
    }
}
