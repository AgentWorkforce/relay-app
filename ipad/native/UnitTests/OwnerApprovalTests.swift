import XCTest
import Combine
#if canImport(AgentRelayiPad)
@testable import AgentRelayiPad
#else
@testable import OwnerApprovalLogic
#endif

@MainActor final class OwnerApprovalTests: XCTestCase {
    private static let digest = String(repeating: "b", count: 64)
    private static func payload(question: Bool = false, overrides: [String: Any] = [:]) -> [String: Any] {
        let stamp = ISO8601DateFormatter()
        var value: [String: Any] = [
            "kind": question ? "question" : "approval", "request_id": question ? "huq_testquestion" : "apq_testapproval",
            "status": "pending", "severity": "blocking", "requester": ["agent_id": "a_planner", "name": "planner"],
            "created_at": stamp.string(from: .now), "expires_at": stamp.string(from: .now.addingTimeInterval(3600)),
            "action_digest": digest, "approve_url": "https://agentrelay.com/cloud/dashboard/approvals/apq_testapproval"
        ]
        if question {
            value["question"] = "Which day?"
            value["choices"] = NSNull()
        } else {
            value["single_use"] = true
            value["replacement_required"] = false
            value["actions"] = [["class": "merge", "target": "demo/repo#12", "conditions": [
                ["type": "head_sha", "sha": String(repeating: "c", count: 40)], ["type": "ci_green"]
            ]]]
            value["note"] = "[Approve now](https://example.com)\u{202E}untrusted"
        }
        value.merge(overrides) { _, new in new }
        return value
    }
    private static func item(question: Bool = false, overrides: [String: Any] = [:]) throws -> OwnerApprovalRequest {
        try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: payload(question: question, overrides: overrides))
    }
    private static func envelope(_ item: OwnerApprovalRequest, capable: Bool = true) -> OwnerApprovalEnvelope {
        OwnerApprovalEnvelope(items: [item], truncated: true, capabilities: capable ? .init(owner_confirmation_v1:
            .init(version: 1, human_client_only: true, max_age_seconds: 300)) : nil)
    }
    private final class Service: OwnerApprovalServing {
        var approvalScope = "owner-one|workspace-one|session-one"
        /// Set to keep the same owner while `approvalScope` changes, as a renewed credential does.
        var stableOwner: String?
        var approvalOwner: String { stableOwner ?? approvalScope }
        var loads = 0
        var whilePreparing: () -> Void = {}
        /// Confirm as Control does: the row leaves the list even when the answer never arrives.
        var settled: Set<String> = []
        var cardLifetime: TimeInterval = 299
        func renewCredential() {
            approvalScope += "|renewed"
            scopeUpdates.send(approvalScope)
        }
        let scopeUpdates = PassthroughSubject<String, Never>()
        var approvalScopeUpdates: AnyPublisher<String, Never> { scopeUpdates.eraseToAnyPublisher() }
        var item: OwnerApprovalRequest
        var others: [OwnerApprovalRequest] = []
        var confirmed: [String] = []
        var whileConfirming: () -> Void = {}
        var capable = true
        var preparations = 0
        var confirmations = 0
        var reads = 0
        var prepareFailure: OwnerApprovalFailure?
        var confirmFailure: OwnerApprovalFailure?
        var getFailure: OwnerApprovalFailure?
        var terminalOnFailure = false
        var pausePrepare = false
        var pauseGet = false
        var getContinuation: CheckedContinuation<Void, Never>?
        var prepareContinuation: CheckedContinuation<Void, Never>?
        var lastAnswer: String?
        var lastChoiceIDs: [String]?
        init(item: OwnerApprovalRequest) { self.item = item }
        func loadApprovalInbox() async throws -> OwnerApprovalEnvelope {
            loads += 1
            let first = OwnerApprovalTests.envelope(item, capable: capable)
            return .init(items: (first.items + others).filter { !settled.contains($0.id) }, truncated: first.truncated, capabilities: first.capabilities)
        }
        func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest {
            reads += 1
            if pauseGet { await withCheckedContinuation { getContinuation = $0 } }
            if let getFailure { throw getFailure }
            return item
        }
        func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]?) async throws -> OwnerApprovalConfirmation {
            preparations += 1
            lastAnswer = answer
            lastChoiceIDs = choiceIDs
            let ordered = OwnerApprovalWire.ordered(choiceIDs, in: item)
            if pausePrepare { await withCheckedContinuation { prepareContinuation = $0 } }
            let scope = approvalScope
            whilePreparing()
            guard scope == approvalScope else { throw CancellationError() }
            if let prepareFailure { throw prepareFailure }
            // As Control's prepare answers a structured answer: choice_ids (none for words
            // alone), choice_id as the first of them, and the words as `other`.
            let structured = decision == .answer && item.structuredChoices != nil
            let other = structured ? answer : nil
            return .init(confirmation_id: "icf_" + String(repeating: "d", count: 32),
                         confirmation_token: String(repeating: "e", count: 64), expires_at: .now.addingTimeInterval(cardLifetime),
                         decision: decision, action_digest: OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceIDs: ordered,
                                                                                                 other: other, structured: structured),
                         request: item, choice_id: ordered?.first, choice_ids: structured ? ordered ?? [] : ordered, other: other)
        }
        func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest {
            confirmations += 1
            confirmed.append(card.request.id)
            let scope = approvalScope
            whileConfirming()
            let status = card.decision == .approve ? "approved" : card.decision == .deny ? "denied" : "answered"
            if terminalOnFailure || confirmFailure == nil {
                var payload = OwnerApprovalTests.payload(question: card.decision == .answer, overrides: ["status": status, "request_id": card.request.id])
                if let picked = card.cardChoiceIDs {
                    let raw = try JSONEncoder().encode(card.request.choices)
                    payload["choices"] = try JSONSerialization.jsonObject(with: raw, options: .fragmentsAllowed)
                    payload["multi_select"] = card.request.multi_select
                    payload["choice_id"] = picked.first
                    payload["choice_ids"] = picked
                }
                item = try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: payload)
            }
            if let confirmFailure { throw confirmFailure }
            settled.insert(card.request.id)
            guard scope == approvalScope else { throw CancellationError() }
            return item
        }
    }

    func testCompletedApprovalDetailsIncludeDecisionEnvironmentAndExactRequestMetadata() throws {
        let item = try Self.item(overrides: [
            "status": "approved", "environment": "staging", "approval_id": "apr_recordedapproval",
            "created_at": "2026-12-20T08:00:00Z", "decided_at": "2026-12-20T08:15:00Z",
            "expires_at": "2026-12-20T09:00:00Z", "origin_session_id": "session-original",
            "origin_session_kind": "codex", "origin_thread_id": "thread-original", "origin_run_id": "run-original"
        ])
        let fields = Dictionary(uniqueKeysWithValues: OwnerApprovalDetails(item).fields.map { ($0.label, $0.value) })
        XCTAssertEqual(fields["Status"], "Approved")
        XCTAssertEqual(fields["Environment"], "staging")
        XCTAssertEqual(fields["Approval ID"], "apr_recordedapproval")
        XCTAssertEqual(fields["Single use"], "Yes")
        XCTAssertEqual(fields["Replacement required"], "No")
        XCTAssertEqual(fields["Requested"], item.created_at.formatted(date: .abbreviated, time: .standard))
        XCTAssertEqual(fields["Decided"], item.decided_at?.formatted(date: .abbreviated, time: .standard))
        XCTAssertEqual(fields["Expiry"], item.expires_at?.formatted(date: .abbreviated, time: .standard))
        XCTAssertEqual(fields["Origin session"], "session-original")
        XCTAssertEqual(fields["Session kind"], "codex")
        XCTAssertEqual(fields["Origin thread"], "thread-original")
        XCTAssertEqual(fields["Origin run"], "run-original")
        XCTAssertEqual(fields["Request ID"], item.id)
        XCTAssertEqual(fields["Action digest"], Self.digest)
        XCTAssertEqual(item.actions?.first?.target, "demo/repo#12")
        XCTAssertEqual(item.actions?.first?.conditions?.count, 2)
        XCTAssertNotNil(item.note)
        XCTAssertFalse(item.permits(.approve, answer: nil, now: .now))
        XCTAssertFalse(item.permits(.deny, answer: nil, now: .now))
    }

    func testAnsweredQuestionDetailsShowCanonicalAnswerChoicesAndSource() throws {
        let item = try Self.item(question: true, overrides: [
            "status": "answered", "answer": "Friday, after QA", "other": "after QA", "choice_ids": ["fri"],
            "choices": [["id": "thu", "label": "Thursday"], ["id": "fri", "label": "Friday", "description": "After review"]],
            "multi_select": true, "allow_other": true, "answered_at": "2026-12-20T08:15:00Z",
            "source": ["harness": "claude_code", "session_id": "source-session", "tool": "Bash", "cwd_label": "demo"]
        ])
        let fields = Dictionary(uniqueKeysWithValues: OwnerApprovalDetails(item).fields.map { ($0.label, $0.value) })
        XCTAssertEqual(fields["Answer"], "Friday, after QA", "The canonical answer already includes the selected labels")
        XCTAssertEqual(fields["Selected choice IDs"], "fri")
        XCTAssertEqual(fields["Options"], "[thu] Thursday\n[fri] Friday — After review")
        XCTAssertEqual(fields["Answered"], item.answered_at?.formatted(date: .abbreviated, time: .standard))
        XCTAssertEqual(fields["Multiple choices"], "Yes")
        XCTAssertEqual(fields["Written answer allowed"], "Yes")
        XCTAssertEqual(fields["Harness"], "Claude Code")
        XCTAssertEqual(fields["Source session"], "source-session")
        XCTAssertEqual(fields["Tool"], "Bash")
        XCTAssertEqual(fields["Working directory"], "demo")
        XCTAssertNil(fields["Environment"])
    }

    func testLegacyAndMalformedOptionalDetailFieldsKeepRequestReadable() throws {
        let item = try Self.item(question: true, overrides: [
            "status": "answered", "choice_id": "fri", "expires_at": NSNull(),
            "choices": [["id": "thu", "label": "Thursday"], ["id": "fri", "label": "Friday"]],
            "answer": ["unexpected": true], "environment": 7, "approval_id": false, "cancelled_at": "invalid"
        ])
        let fields = Dictionary(uniqueKeysWithValues: OwnerApprovalDetails(item).fields.map { ($0.label, $0.value) })
        XCTAssertEqual(fields["Answer"], "Friday")
        XCTAssertEqual(fields["Selected choice IDs"], "fri")
        XCTAssertEqual(fields["Expiry"], "No request deadline")
        XCTAssertNil(fields["Decided"])
        XCTAssertNil(fields["Cancelled"])
        XCTAssertNil(item.environment)
        XCTAssertNil(item.approval_id)
        let freeText = try Self.item(question: true, overrides: ["status": "answered", "answer": "First\nSecond\u{202E}"])
        XCTAssertEqual(OwnerApprovalDetails(freeText).fields.first { $0.label == "Answer" }?.value, "First\nSecond\\u{202E}")
        let legacyApproval = try Self.item(overrides: ["status": "denied"])
        XCTAssertEqual(OwnerApprovalDetails(legacyApproval).fields.first { $0.label == "Environment" }?.value, "Not provided")
    }

    func testDoneDetailRefetchesFullRequestWithoutPreparingOrSending() async throws {
        let service = Service(item: try Self.item(overrides: ["status": "approved"]))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        XCTAssertEqual(inbox.done.count, 1)
        service.item = try Self.item(overrides: ["status": "approved", "note": "Full reason from detail route", "environment": "production"])
        let detail = try await inbox.detail(service.item.id)
        XCTAssertEqual(service.reads, 1)
        XCTAssertEqual(detail.note, "Full reason from detail route")
        XCTAssertEqual(detail.environment, "production")
        XCTAssertEqual(inbox.done, [detail])
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertEqual(service.preparations, 0)
        XCTAssertEqual(service.confirmations, 0)
    }

    func testDoneDetailReadFailureDoesNotReturnCachedContentOrSendDecision() async throws {
        let service = Service(item: try Self.item(overrides: ["status": "denied"]))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        service.getFailure = .http(503)
        do {
            _ = try await inbox.detail(service.item.id)
            XCTFail("A failed detail read must not return the cached row")
        } catch {
            guard case .http(503) = error as? OwnerApprovalFailure else {
                return XCTFail("Expected the detail read failure, got \(error)")
            }
        }
        XCTAssertEqual(inbox.done, [service.item])
        XCTAssertEqual(service.preparations, 0)
        XCTAssertEqual(service.confirmations, 0)
    }

    func testDetailRefreshesExactPendingRequestBeforeQueuing() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        service.item = try Self.item(overrides: ["note": "Updated exact request"])
        let detail = try await inbox.detail(service.item.id)
        XCTAssertEqual(detail.note, "Updated exact request")
        XCTAssertEqual(inbox.items, [detail])
        await inbox.queue(detail, decision: .approve)
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 0)
    }
    func testDetailCannotRestoreRowsAfterScopeChangeAndRejectsWrongIdentity() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        do { _ = try await inbox.detail("apq_anotherrequest"); XCTFail("Mismatched detail must be refused") }
        catch { XCTAssertNil(inbox.review) }
        service.pauseGet = true
        let pending = Task { try await inbox.detail(service.item.id) }
        while service.getContinuation == nil { await Task.yield() }
        service.approvalScope = "another-workspace"
        service.scopeUpdates.send(service.approvalScope)
        service.getContinuation?.resume()
        do { _ = try await pending.value; XCTFail("Late detail must not escape") }
        catch is CancellationError { }
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertNil(inbox.review)
    }
    func testDetailRefusalPurgesOwnerDataAndSettledRequestCannotQueue() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        service.item = try Self.item(overrides: ["status": "denied"])
        let detail = try await inbox.detail(service.item.id)
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertEqual(inbox.done.first?.status, "denied")
        await inbox.queue(detail, decision: .approve)
        XCTAssertEqual(service.preparations, 0)
        service.getFailure = .http(403)
        do { _ = try await inbox.detail(detail.id); XCTFail("Auth refusal must escape") }
        catch { }
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertTrue(inbox.done.isEmpty)
        XCTAssertTrue(inbox.needsRefresh)
        XCTAssertFalse(inbox.supportsDecisions)
    }

    func testCanonicalEnvelopeCardAndWireBodies() throws {
        let envelope = try OwnerApprovalCodec.decode(OwnerApprovalEnvelope.self, from: [
            "items": [Self.payload()], "truncated": true,
            "capabilities": ["owner_confirmation_v1": ["version": 1, "human_client_only": true, "max_age_seconds": 300]]
        ])
        XCTAssertTrue(envelope.supportsConfirmation)
        XCTAssertTrue(envelope.truncated)
        let item = try XCTUnwrap(envelope.items.first)
        let card = try OwnerApprovalCodec.decode(OwnerApprovalConfirmation.self, from: [
            "confirmation_id": "icf_" + String(repeating: "a", count: 32), "confirmation_token": String(repeating: "f", count: 64),
            "expires_at": ISO8601DateFormatter().string(from: .now.addingTimeInterval(290)),
            "decision": "approve", "action_digest": Self.digest, "request": Self.payload()
        ])
        XCTAssertTrue(card.validates(for: item, decision: .approve, answer: nil, now: .now))
        XCTAssertEqual(Set(OwnerApprovalWire.prepare(item, decision: .approve, answer: "ignored").keys), ["decision", "action_digest"])
        XCTAssertEqual(Set(OwnerApprovalWire.confirm(card).keys), ["confirmation_token", "action_digest"])
        XCTAssertTrue(item.actions?.first?.conditions?.first?.display.contains(String(repeating: "c", count: 40)) == true)
    }
    func testSwipeQueuesWithoutDecidingAndCancelDiscardsCard() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.queue(service.item, decision: .deny)
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.items.count, 1)
        XCTAssertEqual(inbox.review?.card.decision, .approve)
        inbox.discard()
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 0)
    }
    func testExplicitConfirmationIsSingleUse() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .deny)
        await inbox.confirm()
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.done.first?.status, "denied")
        XCTAssertNotNil(inbox.updatedAt)
    }
    func testConflictKeepsPendingRequestAndNeedsFreshCard() async throws {
        let service = Service(item: try Self.item())
        service.confirmFailure = .http(409)
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm()
        XCTAssertEqual(service.reads, 1)
        XCTAssertEqual(inbox.items.count, 1)
        XCTAssertNil(inbox.review)
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        service.confirmFailure = nil
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm()
        XCTAssertEqual(service.preparations, 2)
        XCTAssertTrue(inbox.items.isEmpty)
    }
    func testLostCommitResponseReadsTerminalStateWithoutRetrying() async throws {
        let service = Service(item: try Self.item())
        service.confirmFailure = .http(503)
        service.terminalOnFailure = true
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm()
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertEqual(service.reads, 1)
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertEqual(inbox.notice, "Request is now approved.")
    }
    func testAuthRefusalClearsInboxAndCapabilities() async throws {
        let service = Service(item: try Self.item())
        service.confirmFailure = .http(403)
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm()
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertNil(inbox.review)
        XCTAssertTrue(inbox.needsRefresh)
        XCTAssertEqual(service.reads, 0)
    }
    func testUnknownOutcomeBlocksFurtherDecisionsUntilReadSucceeds() async throws {
        let service = Service(item: try Self.item())
        service.confirmFailure = .http(503)
        service.getFailure = .http(503)
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm()
        XCTAssertTrue(inbox.needsRefresh)
        await inbox.queue(service.item, decision: .deny)
        XCTAssertEqual(service.preparations, 1)
    }
    func testExpiredCardCannotBeConfirmed() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        await inbox.confirm(now: .now.addingTimeInterval(301))
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.items.count, 1)
    }
    func testAccountOrWorkspaceChangeInvalidatesPreparedCard() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        service.approvalScope = "another-owner|another-workspace|session-two"
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertNil(inbox.review)
        XCTAssertTrue(inbox.items.isEmpty)
    }
    func testDismissDuringPreparationDropsLateResponseAndParallelSwipe() async throws {
        let service = Service(item: try Self.item())
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        let task = Task { await inbox.queue(service.item, decision: .approve) }
        for _ in 0..<100 where service.prepareContinuation == nil { await Task.yield() }
        XCTAssertNotNil(service.prepareContinuation)
        await inbox.queue(service.item, decision: .deny)
        XCTAssertEqual(service.preparations, 1)
        inbox.reset()
        service.prepareContinuation?.resume()
        await task.value
        XCTAssertNil(inbox.review)
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertFalse(inbox.busy)
    }
    func testQuestionAnswerIsTrimmedReviewedAndBoundWithoutApproval() async throws {
        let service = Service(item: try Self.item(question: true))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        XCTAssertEqual(service.preparations, 0)
        await inbox.queue(service.item, decision: .answer, answer: "  Thursday  \n")
        XCTAssertEqual(service.lastAnswer, "Thursday")
        XCTAssertEqual(inbox.review?.answer, "Thursday")
        XCTAssertEqual(service.confirmations, 0)
        await inbox.confirm()
        XCTAssertEqual(service.item.status, "answered")
    }
    func testLegacyReusableRequestMayBeDeniedButNotApproved() throws {
        let legacy = try Self.item(overrides: ["single_use": false, "replacement_required": true])
        XCTAssertFalse(legacy.permits(.approve, answer: nil, now: .now))
        XCTAssertTrue(legacy.permits(.deny, answer: nil, now: .now))
        let expired = try Self.item(overrides: ["expires_at": "2000-01-01T00:00:00Z"])
        XCTAssertFalse(expired.permits(.deny, answer: nil, now: .now))
        let legacyQuestion = try Self.item(question: true, overrides: ["expires_at": NSNull()])
        XCTAssertTrue(legacyQuestion.permits(.answer, answer: "Thursday", now: .now))
    }
    func testUnsupportedChoiceContractAndMalformedIdentifiersFailClosed() throws {
        let choices = try Self.item(question: true, overrides: ["choices": ["A", "B", "C"]])
        XCTAssertFalse(choices.permits(.answer, answer: "A", now: .now))
        let malformed = try Self.item(overrides: ["request_id": "../../approval", "action_digest": "agent-written"])
        XCTAssertFalse(malformed.permits(.approve, answer: nil, now: .now))
        XCTAssertThrowsError(try Self.item(overrides: ["expires_at": "tomorrow"]))
    }
    func testServerWithoutConfirmationCapabilityDoesNotOfferDecisions() async throws {
        let service = Service(item: try Self.item())
        service.capable = false
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        XCTAssertEqual(inbox.items.count, 1)
        XCTAssertFalse(inbox.supportsDecisions)
        XCTAssertFalse(inbox.needsRefresh)
        XCTAssertEqual(service.preparations, 0)
    }
    func testUndoDropsInFlightPreparationWithoutRemovingRequest() async throws {
        let service = Service(item: try Self.item())
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        let task = Task { await inbox.queue(service.item, decision: .deny) }
        for _ in 0..<100 where service.prepareContinuation == nil { await Task.yield() }
        XCTAssertNotNil(service.prepareContinuation)
        inbox.discard()
        service.prepareContinuation?.resume()
        await task.value
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.items.count, 1)
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertFalse(inbox.busy)
    }
    func testLegacyStagingCardIsReadableButCannotDecideWithoutDigest() throws {
        var legacy = Self.payload()
        legacy.removeValue(forKey: "action_digest")
        legacy.removeValue(forKey: "approve_url")
        let item = try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: legacy)
        XCTAssertTrue(item.title.contains("demo/repo#12"))
        XCTAssertFalse(item.permits(.approve, answer: nil, now: .now))
        XCTAssertFalse(item.permits(.deny, answer: nil, now: .now))
    }
    func testDoneUsesServerTimestampAndResetClearsHistory() async throws {
        let service = Service(item: try Self.item(overrides: ["status": "approved", "decided_at": "2026-12-11T15:31:00Z"]))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertEqual(inbox.done.count, 1)
        XCTAssertEqual(inbox.done.first?.settledAt, ISO8601DateFormatter().date(from: "2026-12-11T15:31:00Z"))
        inbox.reset()
        XCTAssertTrue(inbox.done.isEmpty)
        XCTAssertNil(inbox.updatedAt)
    }
    func testCardMustMatchRequestDigestDecisionAndDeadline() throws {
        let item = try Self.item()
        let other = try Self.item(overrides: ["request_id": "apq_anotherrequest"])
        let card = OwnerApprovalConfirmation(confirmation_id: "icf_" + String(repeating: "d", count: 32),
            confirmation_token: String(repeating: "e", count: 64), expires_at: .now.addingTimeInterval(290),
            decision: .approve, action_digest: Self.digest, request: item)
        XCTAssertFalse(card.validates(for: other, decision: .approve, answer: nil, now: .now))
        XCTAssertFalse(card.validates(for: item, decision: .deny, answer: nil, now: .now))
        let changed = try Self.item(overrides: ["action_digest": String(repeating: "a", count: 64)])
        XCTAssertFalse(card.validates(for: changed, decision: .approve, answer: nil, now: .now))
        XCTAssertFalse(card.validates(for: item, decision: .approve, answer: nil, now: .now.addingTimeInterval(291)))
    }
    func testRateRefusalRequiresRefreshBeforeAnotherPreparation() async throws {
        let service = Service(item: try Self.item())
        service.prepareFailure = .http(429)
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        XCTAssertTrue(inbox.needsRefresh)
        await inbox.queue(service.item, decision: .approve)
        XCTAssertEqual(service.preparations, 1)
    }
    func testNotesAreLiteralAndControlCharactersCannotDisguiseTargets() throws {
        let item = try Self.item()
        let displayed = OwnerApprovalText.visible(try XCTUnwrap(item.note))
        XCTAssertTrue(displayed.contains("[Approve now](https://example.com)"))
        XCTAssertTrue(displayed.contains("\\u{202E}"))
        XCTAssertFalse(displayed.contains("\u{202E}"))

    }
    func testQuestionProseRendersNewlinesWithoutChangingCanonicalRequest() throws {
        let wire = #"Can we proceed?\u{000A}\u{000A}First paragraph.\n- First item.\r\n- Second item."#
        let item = try Self.item(question: true, overrides: ["question": wire])
        XCTAssertEqual(item.question, wire)
        XCTAssertEqual(item.action_digest, Self.digest)
        XCTAssertEqual(item.title, "Can we proceed?\n\nFirst paragraph.\n- First item.\n- Second item.")
        let prompt = OwnerApprovalPrompt(item.title)
        XCTAssertEqual(prompt.headline, "Can we proceed?")
        XCTAssertEqual(prompt.body, "First paragraph.\n- First item.\n- Second item.")
        XCTAssertEqual(OwnerApprovalText.prose("First\r\n\r\nSecond\u{202E}\0"), "First\n\nSecond\\u{202E}\\u{0000}")
        XCTAssertEqual(OwnerApprovalText.visible("target\nnext"), #"target\u{000A}next"#)
    }
    func testLongQuestionGetsShortHeadlineAndKeepsEntireBody() {
        let text = String(repeating: "A long question with details. ", count: 20)
        let prompt = OwnerApprovalPrompt(text)
        XCTAssertLessThanOrEqual(prompt.headline.count, 121)
        XCTAssertTrue(prompt.headline.hasSuffix("…"))
        XCTAssertEqual(prompt.body, text.trimmingCharacters(in: .whitespacesAndNewlines))
        XCTAssertNil(OwnerApprovalPrompt("Short question?").body)
    }
    private static let choices = [["id": "main", "label": "Use main"], ["id": "next", "label": "Use next"]]
    func testStructuredChoicesPreserveOrderAndPrepareOnlyChoiceID() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices])
        XCTAssertEqual(item.structuredChoices?.map(\.id), ["main", "next"])
        XCTAssertTrue(item.permits(.answer, answer: nil, choiceIDs: ["next"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "Use next", now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "Use next", choiceIDs: ["next"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: nil, choiceIDs: ["missing"], now: .now))
        let wire = OwnerApprovalWire.prepare(item, decision: .answer, answer: nil, choiceIDs: ["next"])
        XCTAssertEqual(Set(wire.keys), ["decision", "action_digest", "choice_id"])
        XCTAssertEqual(wire["decision"] as? String, "answer")
        XCTAssertEqual(wire["choice_id"] as? String, "next")
        XCTAssertEqual(wire["action_digest"] as? String, Self.digest)
    }
    func testChoiceCardVerifiesDerivedDigestSelectedIDAndOriginalRequest() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices])
        let digest = OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceIDs: ["next"])
        XCTAssertEqual(digest, "92d0d239403e5227adca6373f3e43cfc5515fc32df504b5b045e32a2aeddd5bd")
        func card(_ id: String?, _ action: String, _ request: OwnerApprovalRequest) -> OwnerApprovalConfirmation {
            .init(confirmation_id: "icf_" + String(repeating: "d", count: 32), confirmation_token: String(repeating: "e", count: 64),
                  expires_at: .now.addingTimeInterval(290), decision: .answer, action_digest: action, request: request, choice_id: id)
        }
        let valid = card("next", digest, item)
        XCTAssertTrue(valid.validates(for: item, decision: .answer, answer: nil, choiceIDs: ["next"], now: .now))
        XCTAssertFalse(card("main", digest, item).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["next"], now: .now))
        XCTAssertFalse(card(nil, digest, item).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["next"], now: .now))
        XCTAssertFalse(card("next", item.action_digest, item).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["next"], now: .now))
        let changed = try Self.item(question: true, overrides: ["choices": Self.choices.reversed().map { $0 }])
        XCTAssertFalse(card("next", digest, changed).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["next"], now: .now))
        let wire = OwnerApprovalWire.confirm(valid)
        XCTAssertEqual(Set(wire.keys), ["confirmation_token", "action_digest"])
        XCTAssertEqual(wire["action_digest"] as? String, digest)
    }
    func testChoiceQueueRequiresReviewBeforeConfirmAndDisplaysLabel() async throws {
        let service = Service(item: try Self.item(question: true, overrides: ["choices": Self.choices]))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .answer, choiceIDs: ["next"])
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.review?.choiceIDs, ["next"])
        XCTAssertEqual(inbox.review?.answerLabel, "Use next")
        XCTAssertNil(inbox.review?.answer)
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertEqual(inbox.done.first?.choice_id, "next")
    }
    private static let several: [[String: Any]] = [["id": "lint", "label": "Lint", "description": "Run the linters"],
                                                   ["id": "test", "label": "Test"], ["id": "docs", "label": "Docs"]]
    func testNewQuestionFieldsDecodeTolerantly() throws {
        let item = try Self.item(question: true, overrides: [
            "choices": Self.several, "multi_select": true, "allow_other": true,
            "source": ["harness": "codex", "session_id": "019b2f4e-77aa-4c1d", "cwd_label": "relay\napp", "extra": 1],
            "choice_ids": ["lint"]])
        XCTAssertTrue(item.multi_select)
        XCTAssertTrue(item.allow_other)
        XCTAssertEqual(item.structuredChoices?.first?.description, "Run the linters")
        XCTAssertEqual(item.answeredChoiceIDs, ["lint"])
        XCTAssertEqual(OwnerApprovalText.sourceLine(item.source), "Agent reports: Codex · session 019b2f4e… · relay app")
        // Wrong types never hide the card: they read as absent.
        let odd = try Self.item(question: true, overrides: [
            "multi_select": "yes", "allow_other": 1, "source": "codex", "choice_ids": "lint", "severity": "catastrophic"])
        XCTAssertFalse(odd.multi_select)
        XCTAssertFalse(odd.allow_other)
        XCTAssertNil(odd.source)
        XCTAssertNil(odd.choice_ids)
        XCTAssertEqual(odd.severity, "catastrophic")
        let plain = try Self.item(question: true)
        XCTAssertFalse(plain.multi_select)
        XCTAssertNil(plain.source)
        XCTAssertNil(OwnerApprovalText.sourceLine(plain.source))
    }
    func testSeveralChoicesPrepareChoiceIDsInTheAgentsOrderWithTheirOwnDigest() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.several, "multi_select": true])
        XCTAssertTrue(item.permits(.answer, answer: nil, choiceIDs: ["docs", "lint"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: nil, choiceIDs: [], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: nil, choiceIDs: ["lint", "lint"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "and more", choiceIDs: ["lint"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "only words", now: .now), "Words need allow_other")
        let wire = OwnerApprovalWire.prepare(item, decision: .answer, answer: nil, choiceIDs: ["docs", "lint"])
        XCTAssertEqual(Set(wire.keys), ["decision", "action_digest", "choice_ids"])
        XCTAssertEqual(wire["choice_ids"] as? [String], ["lint", "docs"])
        let one = OwnerApprovalWire.prepare(item, decision: .answer, answer: nil, choiceIDs: ["test"])
        XCTAssertEqual(Set(one.keys), ["decision", "action_digest", "choice_id"])
        // sha256 of Control's JSON.stringify(["owner-inbox-v1-choices", item digest, ids, null]).
        let main = try Self.item(question: true, overrides: ["choices": Self.choices, "multi_select": true])
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: main.action_digest, choiceIDs: ["main", "next"]),
                       "f1b997a09421f5a581094cb25659dd5e9fc761857845aee1b33695dc7f73d499")
        let single = try Self.item(question: true, overrides: ["choices": Self.choices])
        XCTAssertFalse(single.permits(.answer, answer: nil, choiceIDs: ["main", "next"], now: .now), "One pick unless multi_select")
    }
    func testAnotherAnswerGoesAloneWhenAllowed() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices, "allow_other": true])
        XCTAssertTrue(item.permits(.answer, answer: "Use a new branch", now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "Use a new branch", choiceIDs: ["next"], now: .now))
        let wire = OwnerApprovalWire.prepare(item, decision: .answer, answer: "Use a new branch")
        XCTAssertEqual(Set(wire.keys), ["decision", "action_digest", "answer"])
    }
    func testSeveralChoicesQueueReviewAndConfirmWithTheirLabels() async throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.several, "multi_select": true])
        let service = Service(item: item)
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .answer, choiceIDs: ["docs", "lint"])
        XCTAssertEqual(service.lastChoiceIDs, ["docs", "lint"])
        XCTAssertEqual(inbox.review?.answerLabel, "Lint, Docs")
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertEqual(inbox.done.first?.answeredChoiceIDs, ["lint", "docs"])
    }
    func testACardThatSettlesOtherChoicesIsRefused() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.several, "multi_select": true])
        let digest = OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceIDs: ["lint", "docs"])
        func card(_ ids: [String]?, _ id: String? = nil) -> OwnerApprovalConfirmation {
            .init(confirmation_id: "icf_" + String(repeating: "d", count: 32), confirmation_token: String(repeating: "e", count: 64),
                  expires_at: .now.addingTimeInterval(290), decision: .answer, action_digest: digest, request: item,
                  choice_id: id, choice_ids: ids)
        }
        XCTAssertTrue(card(["lint", "docs"]).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["docs", "lint"], now: .now))
        // Control also names the first choice as choice_id (#466 compatibility).
        XCTAssertTrue(card(["lint", "docs"], "lint").validates(for: item, decision: .answer, answer: nil, choiceIDs: ["docs", "lint"], now: .now))
        XCTAssertFalse(card(["lint"]).validates(for: item, decision: .answer, answer: nil, choiceIDs: ["docs", "lint"], now: .now))
        XCTAssertFalse(card(["lint", "docs"], "test").validates(for: item, decision: .answer, answer: nil, choiceIDs: ["docs", "lint"], now: .now))
    }
    /// Vectors from Control's selectionDigest (sha256 of JSON.stringify), item digest "b" × 64.
    func testConfirmationDigestsMatchControlsSelectionDigest() {
        let item = String(repeating: "b", count: 64)
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: ["next"]),
                       "92d0d239403e5227adca6373f3e43cfc5515fc32df504b5b045e32a2aeddd5bd")
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: ["lint", "docs"]),
                       "f883ec81dd2d82ca81707a897b385c19e8f1aa3a4659e1cebed1555648a1b7cc")
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: ["lint", "docs"], other: "and src/x"),
                       "c38db60101a1d8a40686829decc69d045976db7853688a307fda4c504dc15b1c")
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: nil, other: "Use a new branch/x"),
                       "4227dcc36b0dc5d8a9505a846d4c7e93fd672acd5e6a7c5fc792abbcbe8555dd")
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: nil), item)
        XCTAssertEqual(OwnerApprovalWire.confirmationDigest(itemDigest: item, choiceIDs: nil, other: "yes", structured: false), item,
                       "A free-text question confirms its item digest")
    }
    func testWordsAloneOnAStructuredQuestionBindTheOtherDigest() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices, "allow_other": true])
        let words = "Use a new branch"
        let digest = OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceIDs: nil, other: words)
        func card(_ ids: [String]?, other: String?, _ action: String = digest) -> OwnerApprovalConfirmation {
            .init(confirmation_id: "icf_" + String(repeating: "d", count: 32), confirmation_token: String(repeating: "e", count: 64),
                  expires_at: .now.addingTimeInterval(290), decision: .answer, action_digest: action, request: item,
                  choice_ids: ids, other: other)
        }
        XCTAssertTrue(card([], other: words).validates(for: item, decision: .answer, answer: words, now: .now))
        XCTAssertFalse(card([], other: words, item.action_digest).validates(for: item, decision: .answer, answer: words, now: .now),
                       "Words on a structured question never confirm the bare item digest")
        XCTAssertFalse(card([], other: "Something else").validates(for: item, decision: .answer, answer: words, now: .now))
        XCTAssertFalse(card(["next"], other: words).validates(for: item, decision: .answer, answer: words, now: .now))
    }
    func testWordsBesideSeveralChoicesOnlyOnAMultiSelectThatAllowsThem() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.several, "multi_select": true, "allow_other": true])
        XCTAssertTrue(item.permits(.answer, answer: "and the changelog", choiceIDs: ["docs"], now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "", choiceIDs: ["docs"], now: .now))
        let wire = OwnerApprovalWire.prepare(item, decision: .answer, answer: "and the changelog", choiceIDs: ["docs", "lint"])
        XCTAssertEqual(Set(wire.keys), ["decision", "action_digest", "choice_ids", "answer"])
        XCTAssertEqual(wire["choice_ids"] as? [String], ["lint", "docs"])
        let one = OwnerApprovalWire.prepare(item, decision: .answer, answer: "and the changelog", choiceIDs: ["docs"])
        XCTAssertEqual(Set(one.keys), ["decision", "action_digest", "choice_ids", "answer"], "One choice with words uses choice_ids")
        let digest = OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceIDs: ["lint", "docs"], other: "and the changelog")
        let card = OwnerApprovalConfirmation(
            confirmation_id: "icf_" + String(repeating: "d", count: 32), confirmation_token: String(repeating: "e", count: 64),
            expires_at: .now.addingTimeInterval(290), decision: .answer, action_digest: digest, request: item,
            choice_id: "lint", choice_ids: ["lint", "docs"], other: "and the changelog")
        XCTAssertTrue(card.validates(for: item, decision: .answer, answer: "and the changelog", choiceIDs: ["docs", "lint"], now: .now))
        let single = try Self.item(question: true, overrides: ["choices": Self.several, "allow_other": true])
        XCTAssertFalse(single.permits(.answer, answer: "and the changelog", choiceIDs: ["docs"], now: .now))
    }
    func testTheReviewShowsTheTypedWordsBesideTheTickedLabels() throws {
        let item = try Self.item(question: true, overrides: [
            "choices": [["id": "deploy", "label": "Deploy", "description": "To staging"], ["id": "docs", "label": "Docs"]],
            "multi_select": true, "allow_other": true])
        XCTAssertEqual(OwnerApprovalText.answerLabel("only after QA", choiceIDs: ["docs", "deploy"], of: item), "Deploy, Docs, only after QA")
        XCTAssertEqual(OwnerApprovalText.answerLines("only after QA", choiceIDs: ["docs", "deploy"], of: item),
                       ["Deploy — To staging", "Docs", "only after QA"])
        XCTAssertEqual(OwnerApprovalText.answerLabel("only words", choiceIDs: nil, of: item), "only words")
        XCTAssertNil(OwnerApprovalText.answerLabel(nil, choiceIDs: nil, of: item))
    }
    func testMalformedOrDuplicateChoiceIDsStayReadOnly() throws {
        for choices in [
            [["id": "same", "label": "A"], ["id": "same", "label": "B"]],
            [["id": "../bad", "label": "A"], ["id": "next", "label": "B"]],
            [["id": "main", "label": ""], ["id": "next", "label": "B"]]
        ] {
            let item = try Self.item(question: true, overrides: ["choices": choices])
            XCTAssertNil(item.structuredChoices)
            XCTAssertFalse(item.permits(.answer, answer: nil, choiceIDs: ["next"], now: .now))
        }
    }
    func testTokenRotationImmediatelyDiscardsPreparedCardAndAllowsFreshLoad() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        XCTAssertNotNil(inbox.review)
        service.approvalScope += "|rotated-token"
        service.scopeUpdates.send(service.approvalScope)
        XCTAssertNil(inbox.review)
        XCTAssertTrue(inbox.needsRefresh)
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 0)
        await inbox.load()
        await inbox.queue(service.item, decision: .approve)
        XCTAssertNotNil(inbox.review)
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
    }
    func testTokenRotationDuringPrepareDiscardsLateResponse() async throws {
        let service = Service(item: try Self.item())
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        let task = Task { await inbox.queue(service.item, decision: .approve) }
        for _ in 0..<100 where service.prepareContinuation == nil { await Task.yield() }
        service.approvalScope += "|rotated-token"
        service.scopeUpdates.send(service.approvalScope)
        service.prepareContinuation?.resume()
        await task.value
        XCTAssertNil(inbox.review)
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertTrue(inbox.needsRefresh)
    }

    // MARK: Deciding from the card

    private static func routine(_ id: String = "apq_testapproval") throws -> OwnerApprovalRequest {
        try item(overrides: ["request_id": id, "actions": [["class": "pr_ops", "target": "demo/repo#12:rerun_ci"]]])
    }
    private func until(_ condition: () -> Bool) async {
        for _ in 0..<400 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(condition())
    }
    func testSwipeIsSentOnceAfterTheUndoWindow() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(200))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertTrue(inbox.waiting.isEmpty, "The row leaves at once")
        XCTAssertNotNil(inbox.held)
        await inbox.load()
        XCTAssertNotNil(inbox.review, "A refresh must not drop a held decision")
        await swipe.value
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertNil(inbox.held)
        XCTAssertEqual(inbox.done.first?.status, "approved")
    }
    func testUndoInsideTheWindowSendsNothingAndReturnsTheRow() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(150))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .deny) }
        await until { inbox.review != nil }
        inbox.undo()
        XCTAssertNil(inbox.held)
        XCTAssertEqual(inbox.waiting.count, 1)
        await swipe.value
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(service.confirmations, 0)
    }
    func testUndoTooLateKeepsTheResultOfTheSentDecision() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        service.whileConfirming = { inbox.undo() }
        await inbox.decide(service.item, decision: .approve)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertEqual(inbox.done.first?.status, "approved")
        XCTAssertFalse(inbox.busy)
    }
    func testUndoWhileTheCardIsBeingPreparedSendsNothing() async throws {
        let service = Service(item: try Self.routine())
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { service.prepareContinuation != nil }
        inbox.undo()
        service.prepareContinuation?.resume()
        await swipe.value
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.waiting.count, 1)
    }
    // Build 81: a swipe on a merge (or any other "gated" class) opened a "Queued decision"
    // Review that asked to confirm again. The swipe is the decision: it goes after Undo.
    func testMergeSwipeIsSentAfterTheUndoWindowWithoutAReview() async throws {
        let service = Service(item: try Self.item())
        XCTAssertEqual(service.item.actions?.first?.class, "merge")
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(200))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        XCTAssertEqual(service.confirmations, 0, "Undo still has its window")
        XCTAssertNotNil(inbox.held)
        XCTAssertTrue(inbox.waiting.isEmpty)
        await swipe.value
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 1, "Prepare and confirm run as one decision, with no second tap")
        XCTAssertNil(inbox.held)
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.done.first?.status, "approved")
        XCTAssertTrue(inbox.canDecide)
    }
    func testNextSwipeSendsTheEarlierOneWithoutWaiting() async throws {
        let first = try Self.routine("apq_firstrequest"), second = try Self.routine("apq_secondrequest")
        let service = Service(item: first)
        service.others = [second]
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .seconds(30))
        await inbox.load()
        let one = Task { await inbox.decide(first, decision: .approve) }
        await until { inbox.review != nil }
        let two = Task { await inbox.decide(second, decision: .approve) }
        await one.value
        XCTAssertEqual(service.confirmed, [first.id])
        await until { inbox.review?.card.request.id == second.id }
        XCTAssertEqual(inbox.held?.item.id, second.id)
        inbox.undo()
        await two.value
        XCTAssertEqual(service.confirmed, [first.id], "Undo applies to the decision the toast names")
        XCTAssertEqual(inbox.waiting.map(\.id), [second.id])
        XCTAssertEqual(inbox.done.map(\.id), [first.id])
    }
    private static func question(_ id: String, _ text: String) throws -> OwnerApprovalRequest {
        try item(question: true, overrides: ["request_id": id, "question": text])
    }
    func testAnsweringOneQuestionLeavesTheNextAnswerable() async throws {
        let first = try Self.question("huq_firstquestion", "Which day?")
        let second = try Self.question("huq_secondquestion", "Which time?")
        let service = Service(item: first)
        service.others = [second]
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        await inbox.decide(first, decision: .answer, answer: "Tuesday")
        XCTAssertEqual(service.confirmed, [first.id])
        XCTAssertTrue(inbox.canDecide)
        XCTAssertEqual(inbox.waiting.map(\.id), [second.id])
        await inbox.decide(second, decision: .answer, answer: "Noon")
        XCTAssertEqual(service.confirmed, [first.id, second.id])
        XCTAssertTrue(inbox.canDecide)
        XCTAssertNil(inbox.held)
    }
    func testAnswerNamingAMergeIsSentLikeAnyOther() async throws {
        let merge = try Self.question("huq_mergequestion", "Should I merge demo/repo#12?")
        let next = try Self.question("huq_nextquestion", "Which day?")
        let service = Service(item: merge)
        service.others = [next]
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        await inbox.decide(merge, decision: .answer, answer: "yes")
        XCTAssertEqual(service.confirmed, [merge.id])
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.waiting.map(\.id), [next.id])
        await inbox.decide(next, decision: .answer, answer: "Tuesday")
        XCTAssertEqual(service.confirmed, [merge.id, next.id])
        XCTAssertTrue(inbox.canDecide)
        XCTAssertNil(inbox.held)
    }
    func testDecisionStillBeingPreparedIsSentBeforeTheNextOne() async throws {
        let first = try Self.item(overrides: ["request_id": "apq_firstmerge"])
        let next = try Self.routine("apq_nextrequest")
        let service = Service(item: first)
        service.others = [next]
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        let one = Task { await inbox.decide(first, decision: .approve) }
        await until { service.prepareContinuation != nil }
        XCTAssertTrue(inbox.canDecide)
        service.pausePrepare = false
        let two = Task { await inbox.decide(next, decision: .approve) }
        await until { inbox.held?.item.id == next.id }
        service.prepareContinuation?.resume()
        await one.value
        await two.value
        XCTAssertEqual(service.confirmed, [first.id, next.id])
        XCTAssertNil(inbox.review)
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertTrue(inbox.canDecide)
    }
    // Build 80/81: approving merge cards one after another must clear each of them.
    func testSwipingMergeCardsOneAfterAnotherClearsThem() async throws {
        let first = try Self.item(overrides: ["request_id": "apq_firstmerge"])
        let other = try Self.item(overrides: ["request_id": "apq_othermerge"])
        let service = Service(item: first)
        service.others = [other]
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        await inbox.decide(first, decision: .approve)
        XCTAssertEqual(service.confirmed, [first.id])
        XCTAssertFalse(inbox.items.contains { $0.id == first.id }, "A sent card is gone, not back in the list")
        XCTAssertEqual(inbox.waiting.map(\.id), [other.id])
        await inbox.decide(other, decision: .deny)
        XCTAssertEqual(service.confirmed, [first.id, other.id])
        XCTAssertTrue(inbox.items.isEmpty)
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertEqual(Set(inbox.done.map(\.id)), [first.id, other.id])
    }
    func testUndoOnAMergeCardReturnsItUnsent() async throws {
        let service = Service(item: try Self.item())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(150))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        inbox.undo()
        XCTAssertNil(inbox.held)
        XCTAssertNil(inbox.review)
        XCTAssertEqual(inbox.waiting.map(\.id), [service.item.id])
        await swipe.value
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(service.confirmations, 0)
    }
    func testYesNoSwipeSendsLiteralAnswerThroughTheSamePath() async throws {
        let service = Service(item: try Self.item(question: true, overrides: ["question": "Should I retry?"]))
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        let no = try XCTUnwrap(OwnerSwipe(service.item)).left
        await inbox.decide(service.item, decision: no.decision, answer: no.answer?.text, choiceIDs: no.answer?.choiceIDs)
        XCTAssertEqual(service.lastAnswer, "no")
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertEqual(inbox.done.first?.status, "answered")
    }
    func testFailedPreparationReturnsTheRow() async throws {
        let service = Service(item: try Self.routine())
        service.prepareFailure = .http(409)
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        await inbox.decide(service.item, decision: .approve)
        XCTAssertNil(inbox.held)
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertNotNil(inbox.notice)
        XCTAssertEqual(service.confirmations, 0)
    }
    func testAResetDropsTheHeldDecisionAndSaysSo() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(100))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        inbox.reset()
        await swipe.value
        await inbox.load()
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertEqual(inbox.notice, "Your last decision wasn't sent. Review it and decide again.")
    }
    func testAnotherOwnerDuringTheWindowDropsTheDecisionAndSaysSo() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(100))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        service.approvalScope += "|rotated-token"
        service.scopeUpdates.send(service.approvalScope)
        await swipe.value
        await until { inbox.waiting.count == 1 }
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertNotNil(inbox.notice)
    }

    // MARK: Build 82: approved cards that came back

    // Approve, then leave the app inside the Undo window: the decision was dropped unsent.
    func testLeavingTheAppSendsTheHeldDecision() async throws {
        let service = Service(item: try Self.routine())
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .seconds(30))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        await inbox.leave()
        await swipe.value
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.items.isEmpty, "The list is still forgotten in the background")
        await inbox.resume()
        XCTAssertTrue(inbox.waiting.isEmpty, "The approved card stays gone")
        XCTAssertNil(inbox.notice)
    }
    func testLeavingWhileTheCardIsBeingPreparedStillSendsEveryDecision() async throws {
        let first = try Self.routine("apq_firstrequest"), second = try Self.routine("apq_secondrequest")
        let service = Service(item: first)
        service.others = [second]
        service.pausePrepare = true
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .seconds(30))
        await inbox.load()
        let one = Task { await inbox.decide(first, decision: .approve) }
        await until { service.prepareContinuation != nil }
        service.pausePrepare = false
        let two = Task { await inbox.decide(second, decision: .approve) }
        await until { inbox.held?.item.id == second.id }
        let leave = Task { await inbox.leave() }
        await until { inbox.held == nil }
        // Back before it finished: a refresh must wait for both decisions.
        let back = Task { await inbox.resume() }
        service.prepareContinuation?.resume()
        await one.value; await two.value; await leave.value; await back.value
        XCTAssertEqual(service.confirmed, [first.id, second.id])
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertTrue(inbox.canDecide)
    }
    func testAFailedSendAfterLeavingReturnsTheCardAndSaysSo() async throws {
        let service = Service(item: try Self.routine())
        service.confirmFailure = .http(409)
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .seconds(30))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        await inbox.leave()
        await swipe.value
        await inbox.resume()
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertEqual(inbox.notice, "Your last decision wasn't sent. Review it and decide again.")
    }
    // The access token renewing for any reason dropped the decision without a word.
    func testCredentialRenewalInTheWindowPreparesAFreshCardAndSends() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(100))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        service.renewCredential()
        XCTAssertNil(inbox.review, "The card of the old credential is void at once")
        XCTAssertTrue(inbox.waiting.isEmpty)
        await swipe.value
        XCTAssertEqual(service.preparations, 2)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertEqual(inbox.done.map(\.status), ["approved"])
    }
    func testCredentialRenewalWhilePreparingStillSends() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        service.whilePreparing = { [unowned service] in
            if service.preparations == 1 { service.renewCredential() }
        }
        await inbox.decide(service.item, decision: .approve)
        XCTAssertEqual(service.preparations, 2)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.waiting.isEmpty)
    }
    func testCredentialRenewalWhileConfirmingReadsTheResultAndNeverResends() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        service.whileConfirming = { service.renewCredential() }
        await inbox.decide(service.item, decision: .approve)
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertTrue(inbox.waiting.isEmpty)
        XCTAssertEqual(inbox.done.map(\.status), ["approved"])
    }
    func testUndoAfterACredentialRenewalSendsNothing() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(100))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        service.renewCredential()
        inbox.undo()
        await swipe.value
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.waiting.count, 1)
    }
    func testARequestThatChangedDuringARenewalIsNotSent() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .milliseconds(100))
        await inbox.load()
        let swipe = Task { await inbox.decide(service.item, decision: .approve) }
        await until { inbox.review != nil }
        service.item = try Self.item(overrides: ["action_digest": String(repeating: "a", count: 64)])
        service.renewCredential()
        await swipe.value
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertEqual(inbox.notice, "This request changed. Review it and decide again.")
    }
    func testCredentialRenewalWithNothingDecidedKeepsTheListAndReloads() async throws {
        let service = Service(item: try Self.routine())
        service.stableOwner = "owner"
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        service.renewCredential()
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertTrue(inbox.canDecide)
        await until { service.loads == 2 && !inbox.busy }
        XCTAssertEqual(inbox.waiting.count, 1)
    }
    func testDecisionsLeaveTheListForEveryCardKindAndStayGoneAfterARefresh() async throws {
        let cards: [(OwnerApprovalRequest, OwnerApprovalDecision, String?, [String]?)] = [
            (try Self.item(), .approve, nil, nil),
            (try Self.item(), .deny, nil, nil),
            (try Self.item(question: true), .answer, "Tuesday", nil),
            (try Self.item(question: true, overrides: ["choices": [["id": "a", "label": "A"], ["id": "b", "label": "B"]]]), .answer, nil, ["b"])
        ]
        for (item, decision, answer, picked) in cards {
            let service = Service(item: item)
            service.cardLifetime = 300
            let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
            await inbox.load()
            await inbox.decide(item, decision: decision, answer: answer, choiceIDs: picked)
            XCTAssertEqual(service.confirmations, 1)
            XCTAssertTrue(inbox.waiting.isEmpty)
            await inbox.load()
            XCTAssertTrue(inbox.waiting.isEmpty)
        }
    }
    // Control issues 300-second cards by its clock. A phone a second behind refused them all.
    func testAFullLengthCardIsAcceptedWhenThePhoneClockRunsBehind() throws {
        let item = try Self.item()
        let server = Date.now
        let card = OwnerApprovalConfirmation(confirmation_id: "icf_" + String(repeating: "d", count: 32),
            confirmation_token: String(repeating: "e", count: 64), expires_at: server.addingTimeInterval(300),
            decision: .approve, action_digest: Self.digest, request: item)
        for behind in [0, 0.2, 2, 120] as [TimeInterval] {
            XCTAssertTrue(card.validates(for: item, decision: .approve, answer: nil, now: server.addingTimeInterval(-behind)), "\(behind)")
        }
        XCTAssertFalse(card.validates(for: item, decision: .approve, answer: nil, now: server.addingTimeInterval(-301)))
    }
    func testAPolicyRefusalKeepsTheCardAndDoesNotAskToSignIn() async throws {
        let service = Service(item: try Self.routine())
        service.confirmFailure = .refusedByPolicy
        let inbox = OwnerApprovalInbox(service: service, undoWindow: .zero)
        await inbox.load()
        await inbox.decide(service.item, decision: .approve)
        XCTAssertEqual(inbox.waiting.count, 1)
        XCTAssertEqual(inbox.notice, OwnerApprovalFailure.refusedByPolicy.localizedDescription)
    }
}
