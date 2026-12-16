import XCTest
@testable import RelayDesktopCore

final class DirectoryGroupsTests: XCTestCase {
    private let id = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10"

    func testRetiredGroupsAreDistinguishedAndCountsWorded() {
        let active = DirectoryGroup(displayName: "Research", groupId: id, memberCount: 1, state: "active")
        XCTAssertEqual(DirectoryGroups.label(active), "Research")
        XCTAssertEqual(DirectoryGroups.count(active), "1 member")
        let retired = DirectoryGroup(displayName: " ", groupId: id, memberCount: 3, state: "tombstoned")
        XCTAssertEqual(DirectoryGroups.label(retired), "\(id) (retired)")
        XCTAssertEqual(DirectoryGroups.count(retired), "3 members")
        XCTAssertEqual(DirectoryGroups.count(DirectoryGroup(groupId: id, state: "active")), "")
        XCTAssertEqual(DirectoryGroups.retireQuestion(active), "Retire Research? Members will lose access through this group.")
        XCTAssertEqual(DirectoryGroups.removeLabel(DirectoryGroupMember(name: "Mo", userId: "u")), "Remove Mo from group")
    }

    func testNamesAreTrimmedAndOneToEightyCharacters() {
        XCTAssertEqual(DirectoryGroups.validName("  Research "), "Research")
        XCTAssertNil(DirectoryGroups.validName("   "))
        XCTAssertNil(DirectoryGroups.validName(String(repeating: "x", count: 81)))
        XCTAssertEqual(DirectoryGroups.validName(String(repeating: "é", count: 80))?.count, 80)
        XCTAssertNil(DirectoryGroups.validName("a\nb"))
        let group = DirectoryGroup(displayName: "Research", groupId: id, state: "active")
        XCTAssertFalse(DirectoryGroups.canRename(" Research ", group: group))
        XCTAssertTrue(DirectoryGroups.canRename("Science", group: group))
    }

    func testNonAdminsSeeGroupsReadOnlyNotAsAnError() throws {
        let refused = try JSONDecoder().decode(DirectoryGroupsAnswer.self, from: Data(#"{"outcome":"admin_only","can_manage":false,"groups":[]}"#.utf8))
        XCTAssertFalse(DirectoryGroups.editable(refused))
        XCTAssertNil(DirectoryGroups.notice(refused))
        let member = DirectoryGroupsAnswer(canManage: false, groups: [], outcome: .ok)
        XCTAssertFalse(DirectoryGroups.editable(member))
        let admin = DirectoryGroupsAnswer(canManage: true, groups: [], outcome: .ok)
        XCTAssertTrue(DirectoryGroups.editable(admin))
        XCTAssertFalse(DirectoryGroups.editable(nil))
        let gone = DirectoryGroupsAnswer(canManage: false, groups: [], outcome: .unavailable)
        XCTAssertEqual(DirectoryGroups.notice(gone), DirectoryGroups.unavailable)
        let outage = try JSONDecoder().decode(DirectoryGroupsAnswer.self, from: Data(#"{"outcome":"outage","can_manage":true,"message":"Couldn't load groups. Try again."}"#.utf8))
        XCTAssertNil(outage.groups, "an outage keeps the groups shown")
        XCTAssertEqual(DirectoryGroups.notice(outage), DirectoryGroups.loadFailed)
        let future = try JSONDecoder().decode(DirectoryGroupsAnswer.self, from: Data(#"{"outcome":"something_new","can_manage":true}"#.utf8))
        XCTAssertEqual(future.outcome, .outage)
    }

    func testPolicyIsShownAndTagsNeverImplyAccess() {
        XCTAssertEqual(DirectoryGroups.policy, [
            "Only the core group sees all sessions.",
            "New members start private.",
            "Tags grant no access.",
        ])
        let copy = ([DirectoryGroups.description, DirectoryGroups.readOnly] + DirectoryGroups.policy).joined(separator: " ").lowercased()
        for line in DirectoryGroups.policy where line.lowercased().contains("tag") {
            XCTAssertTrue(line.lowercased().contains("no access"))
        }
        XCTAssertFalse(copy.contains("tags grant access"))
    }
}
