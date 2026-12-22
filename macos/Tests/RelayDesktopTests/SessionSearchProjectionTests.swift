import XCTest
import RelayDesktopCore
@testable import RelayDesktop

@MainActor
final class SessionSearchProjectionTests: XCTestCase {
    private func snapshot(_ query: String) -> SessionSearchSnapshot {
        let rows = LocalSessionRow.merge(uploads: [], sessions: [
            LocalSession(live: true, suggestedName: "one", target: Target(id: "one", kind: .codex), title: "One"),
            LocalSession(live: false, registration: SessionRegistration(addedBySession: false, address: "two@mac", name: "two"), suggestedName: "two", target: Target(id: "two", kind: .codex), title: "Two")
        ])
        return SessionSearchSnapshot(entries: rows.map {
            SessionSearchSnapshot.Entry(row: $0, uploadState: nil, status: nil, onRelay: false, uploadEnabled: nil)
        }, query: query, sort: LocalSessionSort())
    }

    func testEveryGroupingRendersOnlyTheCurrentPage() {
        let input = snapshot("")
        let rows = input.results().rows
        let groups = [SessionTableGroup(key: "First", rows: [rows[0]]),
                      SessionTableGroup(key: "Second", rows: [rows[1]])]
        let page = SessionTableGroup.onPage(groups, rows: [rows[1]])
        XCTAssertEqual(page.map(\.key), ["Second"])
        XCTAssertEqual(page.flatMap(\.rows).map(\.id), [rows[1].id])
        XCTAssertTrue(SessionTableGroup.onPage(groups, rows: []).isEmpty)
    }

    func testHiddenSessionsAreExcludedBeforeSearchAndGroupingUnlessShown() {
        var input = snapshot("")
        input.hiddenSessionIDs = ["codex:one"]
        input.grouping = .harness
        XCTAssertEqual(input.results().rows.map(\.title), ["Two"])
        XCTAssertEqual(input.results().groups.flatMap(\.rows).count, 1)
        input.showHiddenSessions = true
        XCTAssertEqual(input.results().rows.count, 2)
        input.showHiddenSessions = false
        input.hiddenSessionIDs = ["codex:one", "codex:two"]
        XCTAssertTrue(input.results().groups.isEmpty)
    }

    func testMessageFiltersComposeWithSearchAndIncludeOfflineRegistrations() {
        XCTAssertEqual(snapshot("is:on-relay").results().rows.map(\.title), ["Two"])
        XCTAssertEqual(snapshot("is:off-relay").results().rows.map(\.title), ["One"])
        XCTAssertTrue(snapshot("One is:on-relay").results().rows.isEmpty)
        XCTAssertEqual(snapshot("One is:off-relay").results().rows.map(\.title), ["One"])
        XCTAssertEqual(snapshot("").results().rows.count, 2)
        let query = LocalSessionQuery.suggesting("is:active is:on-relay ", field: "is", value: "off-relay")
        XCTAssertEqual(query, "is:active is:off-relay ")
        XCTAssertEqual(snapshot(query).results().rows.map(\.title), ["One"])
        XCTAssertEqual(LocalSessionQuery("is:off-relay").terms.first?.displayTitle, "Not on the relay")
        XCTAssertEqual(LocalSessionQuery("-is:off-relay").terms.first?.displayTitle, "On the relay")
        // Tags carry the names the suggestions give them; a leading - reads Not.
        let titles = LocalSessionQuery("is:active -is:inactive upload:in-progress -upload:local upload:discovering harness:codex -source:claude-code")
            .terms.map(\.displayTitle)
        XCTAssertEqual(titles, ["Active", "Not inactive", "Waiting to upload", "Not local only", "Indexing", "Codex", "Not Claude Code"])
    }

    func testFilterMenuTogglesItsTagsAndCountsThem() {
        XCTAssertEqual(SessionQuickFilter.all.map(\.title), ["Active", "On the relay", "Local only"])
        var search = "fix "
        for filter in SessionQuickFilter.all {
            search = LocalSessionQuery.suggesting(search, field: filter.field, value: filter.value)
        }
        XCTAssertEqual(search, "fix is:active is:on-relay upload:local ")
        XCTAssertEqual(SessionQuickFilter.selectedCount(in: search), 3)
        search = LocalSessionQuery.suggesting(search, field: "is", value: "on-relay")
        XCTAssertEqual(SessionQuickFilter.selectedCount(in: search), 2)
        XCTAssertEqual(SessionQuickFilter.selectedCount(in: "-is:active is:off-relay"), 0, "Opposites and exclusions are not on")
    }

    func testLiveRelayShortcutExcludesOfflineRegistrations() {
        let sessions = [
            LocalSession(live: true, registration: SessionRegistration(addedBySession: false, address: "live@mac", name: "live"), suggestedName: "live", target: Target(id: "live", kind: .claudeTerminal), title: "Live"),
            LocalSession(live: false, registration: SessionRegistration(addedBySession: false, address: "offline@mac", name: "offline"), suggestedName: "offline", target: Target(id: "offline", kind: .claudeTerminal), title: "Offline"),
            LocalSession(live: true, suggestedName: "off", target: Target(id: "off", kind: .codex), title: "Off")
        ]
        let rows = LocalSessionRow.merge(uploads: [], sessions: sessions)
        let input = SessionSearchSnapshot(entries: rows.map {
            SessionSearchSnapshot.Entry(row: $0, uploadState: nil, status: nil, onRelay: nil, uploadEnabled: nil)
        }, query: "is:active is:on-relay", sort: LocalSessionSort())
        XCTAssertEqual(input.results().rows.map(\.title), ["Live"])
        XCTAssertEqual(input.results().rows.count, sessions.filter { $0.live && $0.registration != nil }.count)
    }

    func testEditingDoesNotComputeSynchronouslyAndRapidEditsApplyOnlyLatestQuery() async {
        let projection = SessionSearchProjection()
        projection.schedule(delay: 0) { self.snapshot("") }
        await projection.waitUntilSettled()
        XCTAssertEqual(projection.rows.count, 2)
        var reads = 0
        projection.schedule { reads += 1; return self.snapshot("One") }
        projection.schedule { reads += 1; return self.snapshot("Two") }
        XCTAssertEqual(reads, 0, "The editing turn must not read or filter the session snapshot")
        XCTAssertEqual(projection.rows.count, 2, "Keep the previous results while optimistic edits render")
        await projection.waitUntilSettled()
        XCTAssertEqual(reads, 1, "Coalesce rapid edits before snapshotting or filtering")
        XCTAssertEqual(projection.rows.map(\.title), ["Two"])
    }
    func testCancelledProjectionNeverCommitsPendingQuery() async {
        let projection = SessionSearchProjection()
        projection.schedule { self.snapshot("One") }
        projection.cancel()
        await projection.waitUntilSettled()
        XCTAssertTrue(projection.rows.isEmpty)
    }
    func testGroupingIsPreparedWithTheResultSet() async {
        let projection = SessionSearchProjection()
        projection.schedule(delay: 0) {
            var input = self.snapshot("")
            input.grouping = .harness
            input.harnessNames = ["codex": "Codex"]
            return input
        }
        await projection.waitUntilSettled()
        XCTAssertEqual(projection.appliedGrouping, .harness)
        XCTAssertEqual(projection.groups.map(\.key), ["Codex"])
        XCTAssertEqual(projection.groups.first?.rows.count, 2)
        projection.schedule(delay: 0) { self.snapshot("Two") }
        await projection.waitUntilSettled()
        XCTAssertEqual(projection.appliedGrouping, .none)
        XCTAssertEqual(projection.groups.map(\.key), [""])
        XCTAssertEqual(projection.groups.first?.rows.map(\.title), ["Two"])
    }

}
