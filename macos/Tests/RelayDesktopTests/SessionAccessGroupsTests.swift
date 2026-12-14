import RelayDesktopCore
import XCTest

final class SessionAccessGroupsTests: XCTestCase {
    private let group = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10"

    func testAChipReadsAsLinuxReadsIt() {
        XCTAssertEqual(SessionAccessGroups.chip(group), "shared with \(group)")
        XCTAssertEqual(SessionAccessGroups.removeLabel(group), "Remove shared with \(group)")
        XCTAssertEqual(SessionAccessGroups.removeFailed, "Couldn't remove that group. Try again.")
    }

    func testAFailedRemoveKeepsTheChipsAndAnUnavailableListShowsNone() {
        let ok = SessionAccessGroupsAnswer(groups: [SessionAccessGroup(groupId: group, perm: "read", state: "tombstoned")], outcome: .ok)
        XCTAssertEqual(SessionAccessGroups.after(ok, removing: false), [group])
        XCTAssertEqual(SessionAccessGroups.after(ok, removing: true), [group])
        for outcome in [SessionAccessGroupsOutcome.unavailable, .failed] {
            let answer = SessionAccessGroupsAnswer(groups: [], message: "No.", outcome: outcome)
            XCTAssertEqual(SessionAccessGroups.after(answer, removing: false), [])
            XCTAssertNil(SessionAccessGroups.after(answer, removing: true))
        }
    }

    func testAnUnknownOutcomeReadsAsUnavailable() throws {
        let answer = try JSONDecoder().decode(SessionAccessGroupsAnswer.self,
                                              from: Data(#"{"outcome":"later","groups":[]}"#.utf8))
        XCTAssertEqual(answer.outcome, .unavailable)
    }
}
