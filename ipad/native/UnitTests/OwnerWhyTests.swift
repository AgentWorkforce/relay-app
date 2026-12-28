import XCTest
@testable import AgentRelayiPad

final class OwnerWhyTests: XCTestCase {
    private func item(_ overrides: [String: Any] = [:]) throws -> OwnerApprovalRequest {
        var value: [String: Any] = [
            "kind": "question", "request_id": "huq_testquestion", "status": "pending", "question": "Retry the upload?",
            "requester": ["agent_id": "a_planner", "name": "planner"], "created_at": ISO8601DateFormatter().string(from: .now),
            "action_digest": String(repeating: "b", count: 64)
        ]
        value.merge(overrides) { _, new in new }
        return try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: value)
    }
    private func agent(_ name: String, id: String = "", session: String = "", type: String = "agent") -> RelayAgent {
        RelayAgent(relay: ["id": id, "name": name, "address": "\(name)@test-\(id)", "type": type, "status": "active",
                           "metadata": ["session_id": session] as JSONObject])
    }
    func testOriginFieldsAreReadWhenTheServerSendsThem() throws {
        let value = try item(["origin_session_id": "s1", "origin_session_kind": "codex", "origin_thread_id": "t1", "origin_run_id": "r1"])
        XCTAssertEqual([value.origin_session_id, value.origin_session_kind, value.origin_thread_id, value.origin_run_id], ["s1", "codex", "t1", "r1"])
    }
    func testAbsentNullEmptyOrOddOriginFieldsNeverHideTheRequest() throws {
        for odd in [nil, NSNull(), "", 7, ["id": "s1"]] as [Any?] {
            var fields: [String: Any] = [:]
            for key in ["origin_session_id", "origin_session_kind", "origin_thread_id", "origin_run_id"] { fields[key] = odd }
            let value = try item(fields)
            XCTAssertNil(value.origin_session_id)
            XCTAssertNil(value.origin_session_kind)
            XCTAssertNil(value.origin_thread_id)
            XCTAssertNil(value.origin_run_id)
            XCTAssertTrue(value.permits(.answer, answer: "yes", now: .now))
        }
    }
    /// The card's header and the Why sheet's Open both lead here.
    func testOpenLeadsToTheRecordedSessionBeforeTheAgentThatAsked() throws {
        let asked = try item(["origin_session_id": "s1"])
        let current = agent("planner", id: "a_planner", session: "s2"), origin = agent("planner-earlier", id: "a_other", session: "s1")
        XCTAssertEqual(OwnerRequestOrigin.target(of: asked, in: [current, origin])?.name, "planner-earlier")
        XCTAssertEqual(OwnerRequestOrigin.openLabel(for: asked, agent: "planner", in: [current, origin]), "Open session")
        // The session isn't listed: fall back to the agent, and don't call it the session that asked.
        XCTAssertEqual(OwnerRequestOrigin.target(of: asked, in: [current])?.name, "planner")
        XCTAssertEqual(OwnerRequestOrigin.openLabel(for: asked, agent: "planner", in: [current]), "Open planner's current session")
        // A request from before sessions were recorded matches on the agent's registration ID.
        XCTAssertEqual(OwnerRequestOrigin.target(of: try item(), in: [origin, current])?.name, "planner")
    }
    func testOpenLeadsNowhereWithoutAMatchingID() throws {
        let asked = try item(["origin_session_id": "s1"])
        XCTAssertNil(OwnerRequestOrigin.target(of: asked, in: []))
        XCTAssertNil(OwnerRequestOrigin.target(of: asked, in: [agent("planner", id: "a_impostor", session: "s2")]))
        XCTAssertNil(OwnerRequestOrigin.target(of: asked, in: [agent("planner", id: "a_planner", session: "s1", type: "human")]))
        XCTAssertNil(OwnerRequestOrigin.target(of: try item(["requester": ["agent_id": "", "name": "planner"]]), in: [agent("planner")]))
    }
    func testSessionIsFoundByItsIDAndPrefersTheAgentThatAsked() throws {
        let asked = try item(["origin_session_id": "s1"])
        let other = agent("other", id: "a_other", session: "s1"), planner = agent("renamed", id: "a_planner", session: "s1")
        XCTAssertEqual(OwnerRequestOrigin.session(of: asked, in: [other, planner])?.name, "renamed")
        XCTAssertEqual(OwnerRequestOrigin.session(of: asked, in: [other])?.name, "other")
        XCTAssertNil(OwnerRequestOrigin.session(of: asked, in: [agent("planner", id: "a_planner", session: "s2")]))
    }
    func testAMatchingNameOrAnEmptyIDIsNeverEnough() throws {
        let impostor = agent("planner", id: "a_someone_else", session: "s2")
        XCTAssertNil(OwnerRequestOrigin.requester(of: try item(), in: [impostor]))
        XCTAssertNil(OwnerRequestOrigin.session(of: try item(), in: [agent("planner", id: "a_planner")]))
        let unnamed = try item(["requester": ["agent_id": "", "name": "planner"]])
        XCTAssertNil(OwnerRequestOrigin.requester(of: unnamed, in: [agent("planner")]))
    }
    func testAPersonIsNeverTheAskingAgent() throws {
        let asked = try item(["origin_session_id": "s1"])
        let person = agent("planner", id: "a_planner", session: "s1", type: "human")
        XCTAssertNil(OwnerRequestOrigin.requester(of: asked, in: [person]))
        XCTAssertNil(OwnerRequestOrigin.session(of: asked, in: [person]))
    }
    func testReplyNamesTheRequestAndSaysItIsNotADecision() throws {
        let text = OwnerRequestOrigin.message("yes", about: try item(["question": "First line\n" + String(repeating: "x", count: 300)]))
        XCTAssertTrue(text.hasPrefix("About your request \"First line / xxx"))
        XCTAssertTrue(text.contains("(huq_testquestion). This is a comment, not a decision"))
        XCTAssertTrue(text.hasSuffix("\n\nyes"))
        XCTAssertLessThan(text.count, 300)
    }
    func testProseKeepsLineBreaksButStillShowsHiddenCharacters() {
        XCTAssertEqual(OwnerRequestOrigin.lines("one\r\ntwo\nthree\u{202E}"), "one\ntwo\nthree\\u{202E}")
    }
    func testTryingAgainKeepsTheKeyUntilTheTextChangesOrArrives() {
        var attempt = OwnerReplyAttempt()
        let first = attempt.key(for: "Which day?")
        XCTAssertEqual(attempt.key(for: "Which day?"), first)
        let edited = attempt.key(for: "Which week?")
        XCTAssertNotEqual(edited, first)
        attempt.delivered()
        XCTAssertNotEqual(attempt.key(for: "Which week?"), edited)
    }
}
