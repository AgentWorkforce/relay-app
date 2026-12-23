import XCTest
#if canImport(AgentRelayiPad)
@testable import AgentRelayiPad
#else
@testable import OwnerApprovalLogic
#endif

final class OwnerYesNoTests: XCTestCase {
    private func assertStyle(_ expected: OwnerQuestionStyle, _ questions: [String], line: UInt = #line) {
        for question in questions { XCTAssertEqual(OwnerYesNo.style(of: question), expected, question, line: line) }
    }
    func testPlainYesNoQuestionsCanBeSwiped() {
        assertStyle(.yesNo(yes: .yes, no: .no), [
            "Should I push build 71 now?", "Do you want me to retry the upload?", "Is it OK to restart api.example.com v1.2?",
            "Build 70 passed.\nShould I upload it?", "CI is green, should I rerun the flaky job?", "Ready to go — should I start?",
            "So, can I close the old branch?", "Proceed?", "Keep the old icon? (yes/no)", "Yes or no: should I keep it?",
            "Should I retry or not?", "Would you like me to tidy up?", "  SHOULD WE WAIT?  "
        ])
        XCTAssertEqual(OwnerQuestionStyle.Answer.yes.text, "yes")
        XCTAssertEqual(OwnerQuestionStyle.Answer.no.text, "no")
    }
    func testUnclearQuestionsOfferButtonsAndTextButNoSwipe() {
        assertStyle(.possible, [
            "Should I use Postgres or MySQL?", "Shouldn't we wait?", "Shouldn\u{2019}t we wait?", "Should I not push?",
            "Can you send me the key?", "Can you tell me which day?", "Is there anything else?", "Thursday?",
            "Should I restart it? Should I also clear the cache?", "Should I do it? Which day?",
            "Should I:\n- use A\n- use B\nOK?", "Should I A) wait B) go?", "Do you prefer the blue one?",
            "Reply yes to continue", "Please confirm the plan", "Use A or B? (yes/no)"
        ])
    }
    func testOpenQuestionsNeedWords() {
        assertStyle(.open, ["Which day should we use?", "What should I call it?", "So, how should I name the branch?",
                            "In which region should it run?", "Describe the color you want."])
    }
    private func item(_ overrides: [String: Any]) throws -> OwnerApprovalRequest {
        var value: [String: Any] = [
            "kind": "question", "request_id": "huq_testquestion", "status": "pending", "question": "Retry the upload?",
            "requester": ["agent_id": "a_planner", "name": "planner"], "created_at": ISO8601DateFormatter().string(from: .now),
            "action_digest": String(repeating: "b", count: 64)
        ]
        value.merge(overrides) { _, new in new }
        return try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: value)
    }
    private func choices(_ labels: String...) -> [[String: String]] {
        labels.enumerated().map { ["id": "c\($0.offset)", "label": $0.element] }
    }
    func testTwoOptionsMapToYesAndNoInEitherOrderAndSendTheirID() throws {
        for (options, yes, no) in [(choices("Yes, retry once", "No, fail right away"), "c0", "c1"),
                                   (choices("Don\u{2019}t retry", "Go ahead"), "c1", "c0"), (choices("no", "yes"), "c1", "c0")] {
            guard case .yesNo(let right, let left) = try item(["choices": options]).questionStyle else { return XCTFail("\(options)") }
            XCTAssertEqual(right.choiceIDs, [yes])
            XCTAssertEqual(left.choiceIDs, [no])
            XCTAssertNil(right.text, "An option is answered by its ID alone")
            XCTAssertNil(left.text)
        }
    }
    func testAnExactIDPairIsYesAndNoWhateverTheLabelsSay() throws {
        for (a, b, yes, no) in [("yes", "no", "yes", "no"), ("no", "yes", "yes", "no"), ("approve", "deny", "approve", "deny"),
                                ("deny", "allow", "allow", "deny"), ("YES", "No", "YES", "No")] {
            let options = [["id": a, "label": "Thursday"], ["id": b, "label": "Friday"]]
            guard case .yesNo(let right, let left) = try item(["choices": options]).questionStyle else { return XCTFail("\(a)/\(b)") }
            XCTAssertEqual(right.choiceIDs, [yes])
            XCTAssertEqual(left.choiceIDs, [no])
        }
        // A multi-select pair is ticked, never swiped.
        let pair = [["id": "yes", "label": "Yes"], ["id": "no", "label": "No"]]
        XCTAssertEqual(try item(["choices": pair, "multi_select": true]).questionStyle, .several)
    }
    func testDescriptionsAndNewKeysKeepTheButtons() throws {
        let options: [[String: Any]] = [["id": "a", "label": "Alpha", "description": "First one", "icon": "star"],
                                        ["id": "b", "label": "Beta", "description": NSNull()]]
        let question = try item(["choices": options])
        XCTAssertEqual(question.questionStyle, .choices)
        XCTAssertEqual(question.structuredChoices?.map(\.description), ["First one", nil])
        let wrong: [[String: Any]] = [["id": "a", "label": "Alpha", "description": 3], ["id": "b", "label": "Beta"]]
        XCTAssertEqual(try item(["choices": wrong]).questionStyle, .unavailable)
    }
    func testOtherOptionsAreTappedEvenWhenTheQuestionReadsLikeYesNo() throws {
        for options in [choices("Thursday", "Friday"), choices("Yes", "Yes, later"), choices("Yes", "No", "Later"),
                        choices("Nothing", "Yes"), choices("No. 1", "Yes")] {
            XCTAssertEqual(try item(["choices": options, "question": "Should I retry?"]).questionStyle, .choices, "\(options)")
        }
        XCTAssertEqual(try item(["choices": [["id": "../x", "label": "Yes"], ["id": "n", "label": "No"]]]).questionStyle, .unavailable)
    }
    @MainActor func testOnlyAPickedSideIsYesOrNoAndDescriptionsShow() throws {
        let swipe = try XCTUnwrap(OwnerSwipe(try item([
            "question": "Which one?", "allow_other": true,
            "choices": [["id": "yes", "label": "Yes", "description": "Runs on staging"], ["id": "no", "label": "Hold"]]])))
        XCTAssertEqual(swipe.meaning, ["Yes — Runs on staging", "Hold"])
        XCTAssertEqual(swipe.side(answer: nil, choiceIDs: ["yes"])?.title, "Yes")
        XCTAssertEqual(swipe.side(answer: nil, choiceIDs: ["no"])?.title, "No")
        XCTAssertNil(swipe.side(answer: "Only after lunch", choiceIDs: nil), "The person's own words are neither")
    }
    @MainActor func testSwipeSidesMatchTheAnswerAndOpenQuestionsHaveNone() throws {
        let question = try XCTUnwrap(OwnerSwipe(try item(["question": "Should I retry?"])))
        XCTAssertEqual(question.right.answer?.text, "yes")
        XCTAssertEqual(question.left.answer?.text, "no")
        let approval = try item(["kind": "approval", "request_id": "apq_testapproval", "single_use": false,
                                 "actions": [["class": "pr_ops", "target": "demo/repo#1:rerun_ci"]]])
        let sides = try XCTUnwrap(OwnerSwipe(approval))
        XCTAssertEqual(sides.right.decision, .approve)
        XCTAssertEqual(sides.left.decision, .deny)
        XCTAssertFalse(sides.right.permitted(approval, now: .now), "A reusable request can't be approved by a swipe")
        XCTAssertTrue(sides.left.permitted(approval, now: .now))
        XCTAssertNil(OwnerSwipe(try item(["question": "Which day?"])))
        XCTAssertNil(OwnerSwipe(try item(["question": "Blue or green?"])))
    }
    func testActionNamesAreReadable() {
        XCTAssertEqual(["merge", "pr_ops", "secret_change", ""].map(OwnerApprovalRequest.actionName), ["Merge", "PR ops", "Secret change", ""])
    }
    func testGatedActionsNeedConfirmation() throws {
        func approval(_ name: String, _ target: String) throws -> Bool {
            try item(["kind": "approval", "actions": [["class": name, "target": target]]]).needsConfirmation
        }
        for name in ["merge", "deploy", "release", "destructive", "secret_change", "spend", "a_future_class"] {
            XCTAssertTrue(try approval(name, "demo/repo#1"), name)
        }
        XCTAssertFalse(try approval("pr_ops", "demo/repo#1:rerun_ci"))
        XCTAssertFalse(try approval("external_comms", "reply to product"))
        XCTAssertTrue(try approval("external_comms", "cluster/prod-eu"))
        XCTAssertTrue(try item(["kind": "approval", "actions": []]).needsConfirmation)
        for text in ["Should I merge it?", "Delete the branch?", "Should I rotate the IAM secret?", "Push to production?", "Redeploy?"] {
            XCTAssertTrue(try item(["question": text]).needsConfirmation, text)
        }
        for text in ["Should I retry?", "Is the product page ready?", "Is the emerging plan fine?"] {
            XCTAssertFalse(try item(["question": text]).needsConfirmation, text)
        }
        XCTAssertTrue(try item(["question": "Next?", "choices": choices("Yes, deploy", "No")]).needsConfirmation)
    }
}
