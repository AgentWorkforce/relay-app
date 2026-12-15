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
        let scopeUpdates = PassthroughSubject<String, Never>()
        var approvalScopeUpdates: AnyPublisher<String, Never> { scopeUpdates.eraseToAnyPublisher() }
        var item: OwnerApprovalRequest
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
        init(item: OwnerApprovalRequest) { self.item = item }
        func loadApprovalInbox() async throws -> OwnerApprovalEnvelope { OwnerApprovalTests.envelope(item, capable: capable) }
        func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest {
            reads += 1
            if pauseGet { await withCheckedContinuation { getContinuation = $0 } }
            if let getFailure { throw getFailure }
            return item
        }
        func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceID: String?) async throws -> OwnerApprovalConfirmation {
            preparations += 1
            lastAnswer = answer
            if pausePrepare { await withCheckedContinuation { prepareContinuation = $0 } }
            if let prepareFailure { throw prepareFailure }
            return .init(confirmation_id: "icf_" + String(repeating: "d", count: 32),
                         confirmation_token: String(repeating: "e", count: 64), expires_at: .now.addingTimeInterval(299),
                         decision: decision, action_digest: OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceID: choiceID), request: item, choice_id: choiceID)
        }
        func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest {
            confirmations += 1
            let status = card.decision == .approve ? "approved" : card.decision == .deny ? "denied" : "answered"
            if terminalOnFailure || confirmFailure == nil {
                var payload = OwnerApprovalTests.payload(question: card.decision == .answer, overrides: ["status": status])
                if let choiceID = card.choice_id {
                    payload["choices"] = OwnerApprovalTests.choices
                    payload["choice_id"] = choiceID
                }
                item = try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: payload)
            }
            if let confirmFailure { throw confirmFailure }
            return item
        }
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
    private static let choices = [["id": "main", "label": "Use main"], ["id": "next", "label": "Use next"]]
    func testStructuredChoicesPreserveOrderAndPrepareOnlyChoiceID() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices])
        XCTAssertEqual(item.structuredChoices?.map(\.id), ["main", "next"])
        XCTAssertTrue(item.permits(.answer, answer: nil, choiceID: "next", now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "Use next", now: .now))
        XCTAssertFalse(item.permits(.answer, answer: "Use next", choiceID: "next", now: .now))
        XCTAssertFalse(item.permits(.answer, answer: nil, choiceID: "missing", now: .now))
        let wire = OwnerApprovalWire.prepare(item, decision: .answer, answer: nil, choiceID: "next")
        XCTAssertEqual(Set(wire.keys), ["decision", "action_digest", "choice_id"])
        XCTAssertEqual(wire["decision"] as? String, "answer")
        XCTAssertEqual(wire["choice_id"] as? String, "next")
        XCTAssertEqual(wire["action_digest"] as? String, Self.digest)
    }
    func testChoiceCardVerifiesDerivedDigestSelectedIDAndOriginalRequest() throws {
        let item = try Self.item(question: true, overrides: ["choices": Self.choices])
        let digest = OwnerApprovalWire.confirmationDigest(itemDigest: item.action_digest, choiceID: "next")
        XCTAssertEqual(digest, "92d0d239403e5227adca6373f3e43cfc5515fc32df504b5b045e32a2aeddd5bd")
        func card(_ id: String?, _ action: String, _ request: OwnerApprovalRequest) -> OwnerApprovalConfirmation {
            .init(confirmation_id: "icf_" + String(repeating: "d", count: 32), confirmation_token: String(repeating: "e", count: 64),
                  expires_at: .now.addingTimeInterval(290), decision: .answer, action_digest: action, request: request, choice_id: id)
        }
        let valid = card("next", digest, item)
        XCTAssertTrue(valid.validates(for: item, decision: .answer, answer: nil, choiceID: "next", now: .now))
        XCTAssertFalse(card("main", digest, item).validates(for: item, decision: .answer, answer: nil, choiceID: "next", now: .now))
        XCTAssertFalse(card(nil, digest, item).validates(for: item, decision: .answer, answer: nil, choiceID: "next", now: .now))
        XCTAssertFalse(card("next", item.action_digest, item).validates(for: item, decision: .answer, answer: nil, choiceID: "next", now: .now))
        let changed = try Self.item(question: true, overrides: ["choices": Self.choices.reversed().map { $0 }])
        XCTAssertFalse(card("next", digest, changed).validates(for: item, decision: .answer, answer: nil, choiceID: "next", now: .now))
        let wire = OwnerApprovalWire.confirm(valid)
        XCTAssertEqual(Set(wire.keys), ["confirmation_token", "action_digest"])
        XCTAssertEqual(wire["action_digest"] as? String, digest)
    }
    func testChoiceQueueRequiresReviewBeforeConfirmAndDisplaysLabel() async throws {
        let service = Service(item: try Self.item(question: true, overrides: ["choices": Self.choices]))
        let inbox = OwnerApprovalInbox(service: service)
        await inbox.load()
        await inbox.queue(service.item, decision: .answer, choiceID: "next")
        XCTAssertEqual(service.preparations, 1)
        XCTAssertEqual(service.confirmations, 0)
        XCTAssertEqual(inbox.review?.choiceID, "next")
        XCTAssertEqual(inbox.review?.answerLabel, "Use next")
        XCTAssertNil(inbox.review?.answer)
        await inbox.confirm()
        XCTAssertEqual(service.confirmations, 1)
        XCTAssertEqual(inbox.done.first?.choice_id, "next")
    }
    func testMalformedOrDuplicateChoiceIDsStayReadOnly() throws {
        for choices in [
            [["id": "same", "label": "A"], ["id": "same", "label": "B"]],
            [["id": "../bad", "label": "A"], ["id": "next", "label": "B"]],
            [["id": "main", "label": ""], ["id": "next", "label": "B"]]
        ] {
            let item = try Self.item(question: true, overrides: ["choices": choices])
            XCTAssertNil(item.structuredChoices)
            XCTAssertFalse(item.permits(.answer, answer: nil, choiceID: "next", now: .now))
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

}
