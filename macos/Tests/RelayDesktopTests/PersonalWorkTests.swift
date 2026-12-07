import Foundation
import XCTest
@testable import RelayDesktopCore

/// Every case in `shared/personal-work/cases.json`, over the pinned
/// `session-intel-work-groups/1` goldens in `shared/work-groups/`.
/// `gtk/src/models/personal_work/tests.rs` runs the same cases.
final class PersonalWorkTests: XCTestCase {
    static let shared = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("shared")

    struct Cases: Decodable {
        let cases: [Case]
    }

    struct Case: Decodable {
        struct Answer: Decodable {
            let outcome: WorkGroupsOutcome
            let pages: [String]
            let scope: String?
        }

        struct Local: Decodable {
            let source: String
            let sessionId: String
            let row: String
        }

        struct Expect: Decodable {
            let view: String
            let topics: [Topic]?
        }

        struct Topic: Decodable {
            let topic: String
            let sessions: [Session]
        }

        struct Session: Decodable {
            let key: String
            let depth: Int
            let chat: Chat
        }

        struct Chat: Decodable {
            let kind: String
            let row: String?
            let address: String?
            let reason: String?
        }

        let name: String
        let why: String
        let identity: String
        let workGroupsIdentity: String
        let answer: Answer
        let local: [Local]
        let rosterIdentity: String
        let roster: [RosterAgent]
        let expect: Expect
    }

    static func cases() throws -> [Case] {
        try JSONDecoder().decode(Cases.self, from: Data(contentsOf: shared.appendingPathComponent("personal-work/cases.json"))).cases
    }

    static func page(_ name: String) throws -> JSONValue {
        try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: shared.appendingPathComponent("work-groups/\(name).json")))
    }

    static func chat(_ chat: Case.Chat) -> PersonalWorkChat? {
        switch chat.kind {
        case "local": chat.row.map { .local(row: $0) }
        case "relay": chat.address.map { .relay(address: $0) }
        case "none": chat.reason.flatMap(PersonalWorkNoChat.init(rawValue:)).map { .none($0) }
        default: nil
        }
    }

    /// The view a case gives, flattened to what the case expects.
    static func run(_ test: Case) throws -> PersonalWorkView {
        let answer = WorkGroupsAnswer(outcome: test.answer.outcome, pages: try test.answer.pages.map(page))
        return PersonalWork.view(
            answer: answer, scope: test.answer.scope.flatMap(WorkGroupsScope.init(rawValue:)),
            workspace: "example-workspace", identity: test.identity, workGroupsIdentity: test.workGroupsIdentity,
            local: test.local.map { PersonalWorkLocalSession(source: $0.source, sessionId: $0.sessionId, row: $0.row) },
            roster: test.roster, rosterIdentity: test.rosterIdentity)
    }

    func testEverySharedCase() throws {
        let cases = try Self.cases()
        XCTAssertGreaterThanOrEqual(cases.count, 20)
        for test in cases {
            let view = try Self.run(test)
            switch (test.expect.view, view) {
            case ("reading", .reading), ("unavailable_scope", .unavailableScope), ("unavailable_read", .unavailableRead):
                continue
            case let ("ok", .ok(topics)):
                let expected = try XCTUnwrap(test.expect.topics, test.name)
                XCTAssertEqual(topics.map(\.id), expected.map(\.topic), "\(test.name): \(test.why)")
                for (topic, want) in zip(topics, expected) {
                    XCTAssertEqual(topic.sessions.map(\.id), want.sessions.map(\.key), "\(test.name): \(test.why)")
                    XCTAssertEqual(topic.sessions.map(\.depth), want.sessions.map(\.depth), "\(test.name): \(test.why)")
                    XCTAssertEqual(topic.sessions.map(\.chat), want.sessions.map { Self.chat($0.chat) },
                                   "\(test.name): \(test.why)")
                }
            default:
                XCTFail("\(test.name): expected \(test.expect.view), got \(view). \(test.why)")
            }
        }
    }

    /// Authorized work is never dropped: every member of every group stays.
    func testNoMemberIsDroppedWhateverTheChat() throws {
        for test in try Self.cases() where test.expect.view == "ok" {
            guard case let .ok(topics) = try Self.run(test) else {
                XCTFail("\(test.name): no view"); continue
            }
            for topic in topics {
                XCTAssertEqual(topic.sessions.count, topic.topic.memberCount, test.name)
            }
        }
    }

    /// Without an attested person scope the view shows nothing, whatever
    /// else could be bound.
    func testNoScopeShowsNothingEvenWithVerifiedChats() throws {
        var test = try XCTUnwrap(Self.cases().first { $0.name == "local-and-verified-relay" })
        test = Case(name: test.name, why: test.why, identity: test.identity, workGroupsIdentity: test.workGroupsIdentity,
                    answer: .init(outcome: .ok, pages: test.answer.pages, scope: nil), local: test.local,
                    rosterIdentity: test.rosterIdentity, roster: test.roster, expect: test.expect)
        XCTAssertEqual(try Self.run(test), .unavailableScope)
    }
}
