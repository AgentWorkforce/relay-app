#if DEBUG
import Foundation

/// Exact v1 envelope/card shapes, with synthetic data and no network or sign-in.
/// This tests client behavior; it does not establish mobile human-auth or APNs delivery.
@MainActor final class OwnerApprovalFixture: OwnerApprovalServing {
    static let shared = OwnerApprovalFixture()
    nonisolated static var enabled: Bool {
        RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerApprovals")
    }
    /// A fixed Undo window, so a slow simulator can still reach the toast.
    static var undoSeconds: Int? {
        guard enabled, let value = UserDefaults.standard.string(forKey: "RelayUITestUndoSeconds") else { return nil }
        return Int(value)
    }
    let approvalScope = "owner-approval-offline-fixture"
    private var requests: [[String: Any]]
    private var cards: [String: OwnerApprovalConfirmation] = [:]
    private var answers: [String: String] = [:]
    private(set) var preparations = 0
    private(set) var confirmations = 0
    private(set) var reads = 0
    private var replies: [(to: String, text: String, key: String)] = []
    var report: String {
        let sent = replies.last.map { " replies=\(replies.count) keys=\(Set(replies.map(\.key)).count) to=\($0.to) text=\($0.text)" } ?? ""
        return "prepares=\(preparations) confirms=\(confirmations) reads=\(reads)" + sent
    }
    /// The asking agent as the roster lists it; a request names it only by ID.
    nonisolated static var planner: JSONObject { [
        "id": "fixture-planner", "name": "planner", "status": "active", "address": "planner@test-mini-789",
        "metadata": ["host": "test-mini", "session_id": "session-planner", "session_title": "Release screenshots", "cli": "claudecode"] as JSONObject
    ] }
    func receive(_ message: JSONObject?, key: String?) throws -> JSONObject {
        replies.append((message?["to"] as? String ?? "", message?["text"] as? String ?? "", key ?? ""))
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestWhyReplyFails"), replies.count == 1 { throw OwnerApprovalFailure.http(503) }
        return ["id": "m_why_\(replies.count)"]
    }
    private init() {
        let stamp = ISO8601DateFormatter()
        let common: [String: Any] = [
            "status": "pending", "severity": "urgent", "requester": ["agent_id": "fixture-planner", "name": "planner"],
            "created_at": stamp.string(from: .now), "expires_at": stamp.string(from: .now.addingTimeInterval(3600)),
            "action_digest": String(repeating: "b", count: 64)
        ]
        var approval = common
        approval.merge([
            "kind": "approval", "request_id": "apq_fixtureapproval", "single_use": true, "replacement_required": false,
            "environment": "staging",
            "approve_url": "https://agentrelay.com/cloud/dashboard/approvals/apq_fixtureapproval",
            "actions": [["class": "merge", "target": "demo/repo#12", "conditions": [
                ["type": "head_sha", "sha": String(repeating: "c", count: 40)], ["type": "ci_green"]
            ]]],
            "note": "Synthetic agent note. [Approve now](https://example.com) is plain text."
        ]) { _, new in new }
        var question = common
        question.merge([
            "kind": "question", "request_id": "huq_fixturequestion", "question": "Which day should we use?",
            "choices": NSNull(),
            "approve_url": "https://agentrelay.com/cloud/api/v1/workspaces/00000000-0000-4000-8000-000000000001/delegates/inbox/requests/huq_fixturequestion"
        ]) { _, new in new }
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerChoice") {
            question["choices"] = [["id": "thursday", "label": "Thursday"], ["id": "friday", "label": "Friday"]]
        }
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerProse") {
            question["question"] = #"Can we use the staging upload path?\u{000A}\u{000A}Keep the existing checks.\n- Preserve the reviewed SHA.\n- Use internal testers only."#
            question["severity"] = "blocking"
            requests = [question]
            return
        }
        requests = [approval, question]
        guard ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerSwipe") else { return }
        func ask(_ id: String, _ text: String, _ choices: Any = NSNull()) -> [String: Any] {
            question.merging(["request_id": "huq_" + id, "question": text, "choices": choices, "severity": "normal"]) { _, new in new }
        }
        var rerun = approval
        rerun.merge([
            "request_id": "apq_fixturererun", "severity": "normal", "actions": [["class": "pr_ops", "target": "demo/repo#12:rerun_ci"]],
            "approve_url": "https://agentrelay.com/cloud/dashboard/approvals/apq_fixturererun", "note": "One test timed out on the last run."
        ]) { _, new in new }
        // As relay-control #481 sends it. The choice card has none, like a request made before it.
        let origin: [String: Any] = ["origin_session_id": "session-planner", "origin_session_kind": "claudecode",
                                     "origin_thread_id": NSNull(), "origin_run_id": NSNull()]
        requests = [
            ask("fixtureyesno", "Build 70 passed its checks. Should I tidy up the old screenshots?").merging(origin) { _, new in new },
            rerun.merging(origin) { _, new in new },
            ask("fixturechoice", "Should I also retry the upload once before failing?",
                [["id": "fail", "label": "No, fail right away"], ["id": "retry", "label": "Yes, retry once"]]),
            approval.merging(["origin_session_id": "session-ended"]) { _, new in new }, ask("fixtureunsure", "Should I use the blue icon or the green one?")
                .merging(["requester": ["agent_id": "fixture-gone", "name": "archivist"], "origin_session_id": "session-gone"]) { _, new in new },
            question
        ]
    }
    func loadApprovalInbox() async throws -> OwnerApprovalEnvelope {
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerApprovalForbidden") { throw OwnerApprovalFailure.http(403) }
        return try OwnerApprovalCodec.decode(OwnerApprovalEnvelope.self, from: [
            "items": requests.filter { $0["status"] as? String == "pending" }, "truncated": false,
            "capabilities": ["owner_confirmation_v1": ["version": 1, "human_client_only": true, "max_age_seconds": 300]]
        ])
    }
    func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest {
        reads += 1
        guard let row = requests.first(where: { $0["request_id"] as? String == id }) else { throw OwnerApprovalFailure.http(404) }
        return try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: row)
    }
    func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]?) async throws -> OwnerApprovalConfirmation {
        let request = try await getApprovalRequest(item.id)
        guard request.action_digest == item.action_digest, request.permits(decision, answer: answer, choiceIDs: choiceIDs, now: .now) else {
            throw OwnerApprovalFailure.http(409)
        }
        preparations += 1
        // Shaped as Control's prepare answers: a structured answer names its choices (none
        // for words alone), the first as `choice_id`, and the words it settles as `other`.
        let ordered = OwnerApprovalWire.ordered(choiceIDs, in: request)
        let structured = decision == .answer && request.structuredChoices != nil
        let other = structured ? answer : nil
        let card = OwnerApprovalConfirmation(
            confirmation_id: "icf_" + String(format: "%032lx", preparations),
            confirmation_token: String(repeating: "a", count: 64), expires_at: .now.addingTimeInterval(299),
            decision: decision, action_digest: OwnerApprovalWire.confirmationDigest(itemDigest: request.action_digest, choiceIDs: ordered,
                                                                                    other: other, structured: structured),
            request: request, choice_id: ordered?.first, choice_ids: structured ? ordered ?? [] : ordered, other: other)
        cards[card.confirmation_id] = card
        if decision == .answer {
            answers[card.confirmation_id] = OwnerApprovalText.answerLabel(answer, choiceIDs: ordered, of: request)
        }
        return card
    }
    func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest {
        confirmations += 1
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerApprovalConflict"), confirmations == 1 {
            throw OwnerApprovalFailure.http(409)
        }
        guard let issued = cards.removeValue(forKey: card.confirmation_id), issued.confirmation_token == card.confirmation_token,
              issued.action_digest == card.action_digest, issued.expires_at > .now,
              let index = requests.firstIndex(where: { $0["request_id"] as? String == issued.request.id }),
              requests[index]["status"] as? String == "pending" else { throw OwnerApprovalFailure.http(409) }
        if let picked = issued.cardChoiceIDs { requests[index]["choice_id"] = picked.first; requests[index]["choice_ids"] = picked }
        if let answer = answers.removeValue(forKey: issued.confirmation_id) { requests[index]["answer"] = answer }
        if issued.decision == .approve { requests[index]["approval_id"] = "apr_fixtureapproval" }
        requests[index]["status"] = issued.decision == .approve ? "approved" : issued.decision == .deny ? "denied" : "answered"
        requests[index][issued.decision == .answer ? "answered_at" : "decided_at"] = ISO8601DateFormatter().string(from: .now)
        cards = cards.filter { $0.value.request.id != issued.request.id }
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerApprovalResponseLost") {
            throw OwnerApprovalFailure.http(503)
        }
        return try await getApprovalRequest(issued.request.id)
    }
}
#endif
