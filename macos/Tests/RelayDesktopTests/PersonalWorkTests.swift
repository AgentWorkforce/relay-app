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
            /// A golden's name in `shared/work-groups/`, or a synthetic page.
            let pages: [JSONValue]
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
            let reason: String?
        }

        let name: String
        let why: String
        let identity: String
        let workspace: String
        let workGroupsIdentity: String
        let scope: String?
        let readFailed: Bool
        let answer: Answer?
        let local: [Local]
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
        case "none": chat.reason.flatMap(PersonalWorkNoChat.init(rawValue:)).map { .none($0) }
        default: nil
        }
    }

    static func run(_ test: Case, scope: WorkGroupsScope?? = nil) throws -> PersonalWorkView {
        let answer = try test.answer.map { answer in
            WorkGroupsAnswer(outcome: answer.outcome, pages: try answer.pages.map { value in
                if case let .string(name) = value { return try page(name) }
                return value
            })
        }
        let chats = PersonalWorkChats(
            local: test.local.map { PersonalWorkLocalSession(source: $0.source, sessionId: $0.sessionId, row: $0.row) },
            roster: test.roster)
        return PersonalWork.view(scope: scope ?? test.scope.flatMap(WorkGroupsScope.init(rawValue:)), answer: answer,
                                 readFailed: test.readFailed, workspace: test.workspace, identity: test.identity,
                                 workGroupsIdentity: test.workGroupsIdentity, chats: chats)
    }

    func testEverySharedCase() throws {
        let cases = try Self.cases()
        XCTAssertGreaterThanOrEqual(cases.count, 23)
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
    /// could be opened.
    func testNoScopeShowsNothingEvenWithALocalSession() throws {
        let test = try XCTUnwrap(Self.cases().first { $0.name == "local-session" })
        XCTAssertEqual(try Self.run(test, scope: .some(nil)), .unavailableScope)
        XCTAssertEqual(try Self.run(test, scope: .some(.workspace)), .unavailableScope)
    }
}
