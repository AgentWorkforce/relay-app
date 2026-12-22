import XCTest
@testable import AgentRelayiPad

/// The sender-side deliveries answer yields at most software acceptance, and
/// only for the intended recipient's immutable agent ID and the exact
/// message. Names and IDs here are invented.
final class OutgoingReceiptTests: XCTestCase {
    private let at = "2026-10-08T12:55:15.000Z"
    private var atDate: Date { try! Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(at) }
    private let author = OutgoingAuthor(personID: "a_unit_person", workspaceID: "unit-workspace", server: "https://unit.example")!
    /// The intended recipient: agent ID A.
    private let recipient = OutgoingRecipient(name: "unit-recipient", agentID: "a_unit_A")
    private let agent = RelayAgent(conversation: ["participants": [["agent_name": "unit-recipient"]]])

    /// By default a history row whose server author ID is the signed-in person's.
    private func binding(session: Int = 1, live: Bool = true, signedIn: OutgoingAuthor?? = .none,
                         sent: OutgoingSendRecord? = nil, authorID: String = "a_unit_person",
                         selected: String? = "conversation:unit-recipient", agent: RelayAgent? = nil,
                         thread: String? = "dm_unit", recipient: OutgoingRecipient?? = .none, isAgent: Bool = true,
                         message: String? = "m_unit_1") -> OutgoingReceiptBinding? {
        OutgoingReceiptBinding.current(session: session, live: live, signedIn: signedIn ?? author, sent: sent, authorID: authorID,
                                       selectedConversation: selected, agent: agent ?? self.agent, threadID: thread,
                                       recipient: recipient ?? self.recipient, recipientIsAgent: isAgent, messageID: message)
    }

    private func row(id: String? = "a_unit_A", name: String = "unit-recipient", state: String = "delivered",
                     status: String = "delivered", accepted: Bool = true, extra: [String: Any] = [:]) -> [String: Any] {
        var row: [String: Any] = ["id": "d_unit", "agent_name": name, "state": state, "status": status, "created_at": at]
        if let id { row["agent_id"] = id }
        if accepted { row["accepted_at"] = at }
        return row.merging(extra) { $1 }
    }

    private func answer(_ rows: [[String: Any]], message: String = "m_unit_1") -> [String: Any] {
        ["message_id": message, "deliveries": rows]
    }

    private func decode(_ data: Any) throws -> OutgoingReceipt {
        OutgoingReceipt.decode(deliveries: data, for: try XCTUnwrap(binding()))
    }

    // MARK: Settlement

    func testAcceptedRowForTheExactRecipientIsAcceptedNotRead() throws {
        let receipt = try decode(answer([row()]))
        XCTAssertEqual(receipt.settlement, .accepted(at: atDate))
        XCTAssertNil(receipt.explicitConsume)
        XCTAssertEqual(receipt.word(sendState: "Sent"), "Delivered")
        XCTAssertEqual(try decode(answer([row(state: "replied", extra: ["replied_at": at])])).settlement, .accepted(at: atDate))
    }

    func testConsumedAckedAndReadAtAllSetIsStillNotRead() throws {
        let everything = row(state: "consumed", status: "acked",
                             extra: ["acked_at": at, "read_at": at, "delivered_at": at, "replied_at": at, "reply_message_id": "m_unit_r"])
        let receipt = try decode(answer([everything]))
        XCTAssertEqual(receipt.settlement, .accepted(at: atDate))
        XCTAssertEqual(receipt.legacyCursorAt, atDate, "read_at is kept as a legacy cursor only")
        XCTAssertNil(receipt.explicitConsume, "no wire value yields an explicit consume")
        XCTAssertEqual(receipt.word(sendState: "Sent"), "Delivered")
    }

    func testSocketWriteWithoutAcceptanceIsNotAccepted() throws {
        let socketOnly = row(state: "queued", status: "delivered", accepted: false, extra: ["delivered_at": at])
        XCTAssertEqual(try decode(answer([socketOnly])).settlement, .pending)
        XCTAssertEqual(try decode(answer([row(accepted: false)])).settlement, .pending, "an accepted state without accepted_at")
        XCTAssertEqual(try decode(answer([row(extra: ["accepted_at": "not a time"])])).settlement, .pending)
        XCTAssertEqual(try decode(answer([socketOnly])).word(sendState: "Sent"), "Sent")
    }

    func testFailedAndDeadLetteredRowsShowDeliveryFailure() throws {
        let failed = try decode(answer([row(state: "failed", status: "failed", accepted: false, extra: ["error": "unit"])]))
        let dead = try decode(answer([row(state: "failed", status: "dead_lettered", accepted: false, extra: ["dead_lettered_at": at])]))
        XCTAssertEqual(failed.settlement, .failed)
        XCTAssertEqual(dead.settlement, .failed)
        XCTAssertEqual(failed.word(sendState: "Sent"), "Could not deliver")
        XCTAssertEqual(dead.word(sendState: "Queued"), "Could not deliver")
    }

    func testUnknownStateIsUnknown() throws {
        XCTAssertEqual(try decode(answer([row(state: "explicit_consume")])).settlement, .unknown)
        XCTAssertEqual(try decode(answer([row(extra: ["state": NSNull()])])).settlement, .unknown)
    }

    // MARK: Mismatch

    func testRecipientsNameUnderAnotherOrNoIDIsUnknown() throws {
        XCTAssertEqual(try decode(answer([row(id: "a_unit_B")])), .unknown, "name matches, agent ID B")
        XCTAssertEqual(try decode(answer([row(id: nil)])), .unknown, "name matches, no agent ID")
        XCTAssertEqual(try decode(answer([row(), row(id: "a_unit_B")])), .unknown, "an impostor row makes it ambiguous")
        XCTAssertEqual(try decode(answer([row(), row()])), .unknown, "two rows for one recipient")
    }

    func testEchoedSenderAndOtherRecipientsRowsSayNothing() throws {
        XCTAssertEqual(try decode(answer([row(id: "a_unit_person", name: "unit-person")])), .unknown, "the sender's own identity")
        XCTAssertEqual(try decode(answer([row(id: "a_unit_echoed", name: "unit-echoed")])), .unknown,
                       "an identity the send echoed, not the intended recipient")
        XCTAssertEqual(try decode(answer([row(id: "a_unit_other", name: "unit-other")])), .unknown, "a row for another recipient")
        XCTAssertEqual(try decode(answer([row(id: "a_unit_echoed", name: "unit-echoed"), row()])).settlement, .accepted(at: atDate),
                       "only the intended recipient's row counts")
        XCTAssertEqual(try decode(answer([row(name: "unit-renamed")])).settlement, .accepted(at: atDate),
                       "the immutable ID decides, not the name")
    }

    func testAnswerForAnotherMessageIsUnknown() throws {
        XCTAssertEqual(try decode(answer([row()], message: "m_unit_2")), .unknown)
        XCTAssertEqual(try decode(["deliveries": [row()]]), .unknown, "no message_id")
    }

    func testEmptyAndMalformedAnswersAreUnknown() throws {
        XCTAssertEqual(try decode(answer([])), .unknown)
        XCTAssertEqual(try decode([row()]), .unknown, "an array, not the data object")
        XCTAssertEqual(try decode("unavailable"), .unknown)
        XCTAssertEqual(try decode(["message_id": "m_unit_1"]), .unknown)
        XCTAssertEqual(try decode(["message_id": "m_unit_1", "deliveries": "x"]), .unknown)
        XCTAssertEqual(try decode(answer([row(id: nil, name: "unit-third")])), .unknown)
    }

    // MARK: Explicit consume (Relaycast delivery settlement v1)

    private func evidence(_ kind: String, _ changes: [String: Any?] = [:]) -> [String: Any] {
        var object: [String: Any] = ["message_id": "m_unit_1", "evidence_id": "e_unit_\(kind)", "kind": kind,
                                     "adapter": "unit-adapter", "session_id": "s_unit", "turn_id": "t_unit",
                                     "source_at": NSNull(), "source_authority": NSNull(), "observed_at": at,
                                     "delivery_id": "d_unit", "recipient_agent_id": "a_unit_A", "recorded_at": at]
        for (key, value) in changes { object[key] = value }
        return object
    }

    private func consumed(settlement: [String: Any?]? = [:], consume: [String: Any?]? = [:],
                          accepted: Bool = true) -> [String: Any] {
        var extra: [String: Any] = ["acked_at": at, "read_at": at]
        if let settlement { extra["settlement"] = evidence("native_accepted", settlement) }
        if let consume { extra["explicit_consume"] = evidence("explicit_consume", consume) }
        return row(state: accepted ? "delivered" : "queued", accepted: accepted, extra: extra)
    }

    private func label(_ row: [String: Any], isAgent: Bool = true) throws -> String {
        let bound = try XCTUnwrap(binding(isAgent: isAgent))
        return OutgoingReceipt.decode(deliveries: answer([row]), for: bound).word(sendState: "Sent")
    }

    func testProvenConsumeForAnAgentIsRead() throws {
        XCTAssertEqual(try label(consumed()), "Read")
        XCTAssertEqual(try label(consumed(settlement: ["turn_id": nil], consume: ["turn_id": nil])), "Read", "null turn on both")
        XCTAssertEqual(try label(consumed(consume: ["consume_turn_id": "t_unit_2"])), "Read")
        XCTAssertEqual(try label(consumed(settlement: ["source_at": at, "source_authority": "unit-authority"])), "Read")
        let receipt = try decode(answer([consumed()]))
        XCTAssertEqual(receipt.explicitConsume?.consume.evidenceID, "e_unit_explicit_consume")
    }

    func testSameEvidenceForAPersonOrUnknownKindIsOnlyAccepted() throws {
        XCTAssertEqual(try label(consumed(), isAgent: true), "Read")
        XCTAssertEqual(try label(consumed(), isAgent: false), "Delivered", "a person's or unknown kind of recipient")
    }

    func testConsumeWithoutSettlementIsNotRead() throws {
        XCTAssertEqual(try label(consumed(settlement: nil)), "Delivered")
        XCTAssertEqual(try label(consumed(consume: nil)), "Delivered")
    }

    func testMismatchedBindingBetweenSettlementAndConsumeIsNotRead() throws {
        XCTAssertEqual(try label(consumed(consume: ["adapter": "unit-adapter-2"])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["session_id": "s_unit_2"])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["turn_id": "t_unit_2"])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["turn_id": nil])), "Delivered", "null against a turn")
    }

    func testConsumeForAnotherMessageRecipientOrDeliveryIsNotRead() throws {
        for key in ["message_id", "recipient_agent_id", "delivery_id"] {
            XCTAssertEqual(try label(consumed(consume: [key: "x_unit_other"])), "Delivered", "consume \(key)")
            XCTAssertEqual(try label(consumed(settlement: [key: "x_unit_other"])), "Delivered", "settlement \(key)")
        }
        var noDeliveryID = consumed()
        noDeliveryID["id"] = nil
        XCTAssertEqual(try label(noDeliveryID), "Sent", "a row with no id is not authoritative")
    }

    func testWrongKindIsNotRead() throws {
        XCTAssertEqual(try label(consumed(consume: ["kind": "native_accepted"])), "Delivered")
        XCTAssertEqual(try label(consumed(settlement: ["kind": "explicit_consume"])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["kind": "read"])), "Delivered")
    }

    func testMissingOrMalformedProvenanceIsNotRead() throws {
        for key in ["session_id", "recorded_at", "observed_at", "evidence_id", "adapter", "message_id",
                    "delivery_id", "recipient_agent_id", "kind"] {
            XCTAssertEqual(try label(consumed(consume: [key: nil])), "Delivered", "no \(key)")
            XCTAssertEqual(try label(consumed(consume: [key: ""])), "Delivered", "empty \(key)")
        }
        XCTAssertEqual(try label(consumed(consume: ["recorded_at": "not a time"])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["session_id": 7])), "Delivered")
        XCTAssertEqual(try label(consumed(consume: ["source_at": at])), "Delivered", "source_at without source_authority")
        XCTAssertEqual(try label(consumed(consume: ["source_authority": "unit-authority"])), "Delivered", "authority without time")
        XCTAssertEqual(try label(consumed(settlement: ["consume_turn_id": "t_unit"])), "Delivered", "consume field on settlement")
        var notObject = consumed()
        notObject["explicit_consume"] = "explicit_consume"
        XCTAssertEqual(try label(notObject), "Delivered")
    }

    func testLegacyConsumedAckedAndReadAtAreAcceptedNotRead() throws {
        XCTAssertEqual(try label(row(state: "consumed", status: "acked", extra: ["acked_at": at, "read_at": at])), "Delivered")
        XCTAssertEqual(try label(row(state: "replied", extra: ["replied_at": at, "read_at": at])), "Delivered")
    }

    func testConsumeWithoutAcceptanceIsNeitherReadNorAccepted() throws {
        XCTAssertEqual(try label(consumed(accepted: false)), "Sent")
        var acceptedState = consumed()
        acceptedState["accepted_at"] = NSNull()
        XCTAssertEqual(try label(acceptedState), "Sent")
    }

    func testExplicitConsumeModelNeedsMatchingEvidence() throws {
        let settlement = try XCTUnwrap(RecordedDeliveryEvidence(evidence("native_accepted")))
        let consume = try XCTUnwrap(RecordedDeliveryEvidence(evidence("explicit_consume")))
        XCTAssertNotNil(ExplicitConsume(settlement: settlement, consume: consume,
                                        messageID: "m_unit_1", recipientAgentID: "a_unit_A", deliveryID: "d_unit"))
        XCTAssertNil(ExplicitConsume(settlement: consume, consume: settlement,
                                     messageID: "m_unit_1", recipientAgentID: "a_unit_A", deliveryID: "d_unit"))
        XCTAssertNil(ExplicitConsume(settlement: settlement, consume: consume,
                                     messageID: "m_unit_1", recipientAgentID: "a_unit_B", deliveryID: "d_unit"))
        XCTAssertNil(RecordedDeliveryEvidence(nil))
        XCTAssertNil(RecordedDeliveryEvidence(NSNull()))
    }

    // MARK: Label

    func testLabelShowsTimesOnlyFromEvidence() throws {
        let readAt = atDate.addingTimeInterval(180)
        let iso = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(readAt)
        let read = try decode(answer([consumed(consume: ["recorded_at": iso])]))
        let time = { (date: Date) in date.formatted(.dateTime.hour().minute()) }
        XCTAssertEqual(read.label(sendState: "Sent", sentAt: atDate), "Delivered \(time(atDate)) · Read \(time(readAt))")
        let accepted = try decode(answer([row(extra: ["read_at": at])]))
        XCTAssertEqual(accepted.label(sendState: "Sent", sentAt: atDate), "Delivered \(time(atDate))", "read_at is not a read")
        XCTAssertEqual(OutgoingReceipt.unknown.label(sendState: "Sent"), "Sent · delivery unknown")
        XCTAssertEqual(OutgoingReceipt(settlement: .unknown, legacyCursorAt: atDate).label(sendState: "Queued"), "Queued · delivery unknown")
        XCTAssertEqual(OutgoingReceipt(settlement: .pending).label(sendState: "Sent"), "Sent")
        XCTAssertEqual(OutgoingReceipt(settlement: .failed).label(sendState: "Sent"), "Could not deliver")
        let earlier = atDate.addingTimeInterval(-3 * 86_400)
        XCTAssertEqual(accepted.label(sendState: "Sent", sentAt: earlier),
                       "Delivered \(atDate.formatted(.dateTime.month(.abbreviated).day())) \(time(atDate))")
    }

    func testRecheckDelayIsShortOnlyForAnHourAfterSending() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        XCTAssertEqual(OutgoingReceipt.recheckDelay(sentAt: now.addingTimeInterval(-60), now: now), 30)
        XCTAssertEqual(OutgoingReceipt.recheckDelay(sentAt: now.addingTimeInterval(-3_599), now: now), 30)
        XCTAssertEqual(OutgoingReceipt.recheckDelay(sentAt: now.addingTimeInterval(-3_600), now: now), 300)
        XCTAssertEqual(OutgoingReceipt.recheckDelay(sentAt: nil, now: now), 300, "no send time: treated as old")
    }

    func testTimeCarriesTheDateOnlyOnAnotherDay() {
        let sent = Date(timeIntervalSince1970: 1_800_000_000)
        let sameDay = sent.addingTimeInterval(60)
        XCTAssertEqual(OutgoingReceipt.time(sameDay, sentAt: sent), sameDay.formatted(.dateTime.hour().minute()))
        XCTAssertEqual(OutgoingReceipt.time(sameDay, sentAt: nil), sameDay.formatted(.dateTime.hour().minute()))
        let nextDay = sent.addingTimeInterval(2 * 86_400)
        XCTAssertEqual(OutgoingReceipt.time(nextDay, sentAt: sent),
                       "\(nextDay.formatted(.dateTime.month(.abbreviated).day())) \(nextDay.formatted(.dateTime.hour().minute()))")
    }

    func testNamedTargetTakesTheRecipientsIDFromTheAnswer() throws {
        let named = { (data: [String: Any]) in
            OutgoingReceipt.applying(data, to: .named("unit-recipient", isAgent: true, message: "m_unit_1", in: data), kept: nil)
        }
        XCTAssertNotNil(named(answer([consumed()]))?.explicitConsume)
        XCTAssertNil(named(answer([row(name: "someone-else")])), "no row for the recipient")
        XCTAssertNil(named(answer([row(), row(id: "a_unit_B")])), "two agents under one name")
        XCTAssertNil(named(answer([row(id: nil)])), "a row without an agent ID")
        XCTAssertNil(named(answer([row()], message: "m_unit_2")), "an answer for another message")
        let gone = answer([])
        XCTAssertEqual(OutgoingReceipt.applying(gone, to: .named("unit-recipient", isAgent: true, message: "m_unit_1", in: gone),
                                                kept: named(answer([consumed()])))?.settlement, .unknown, "a removed row withdraws it")
    }

    func testLabelForEachState() throws {
        let proven = try XCTUnwrap(ExplicitConsume(
            settlement: try XCTUnwrap(RecordedDeliveryEvidence(evidence("native_accepted"))),
            consume: try XCTUnwrap(RecordedDeliveryEvidence(evidence("explicit_consume"))),
            messageID: "m_unit_1", recipientAgentID: "a_unit_A", deliveryID: "d_unit"))
        let ordinary = RelayAgent(relay: ["name": "unit-recipient"]).sentStateLabel
        let continuing = RelayAgent(relay: ["name": "unit-recipient",
                                            "metadata": ["source": "relay-desktop", "mobile_native_continuation_enabled": true]]).sentStateLabel
        let handoff = RelayAgent(relay: ["name": "unit-recipient",
                                         "metadata": ["source": "relay-desktop", "cli": "claude", "mobile_handoff_enabled": true]]).sentStateLabel
        XCTAssertEqual([ordinary, continuing, handoff], ["Sent", "Queued", "Queued"])
        for sendState in [ordinary, continuing, handoff] {
            XCTAssertEqual(OutgoingReceipt.unknown.word(sendState: sendState), sendState)
            XCTAssertEqual(OutgoingReceipt(settlement: .pending).word(sendState: sendState), sendState)
            XCTAssertEqual(OutgoingReceipt(settlement: .failed).word(sendState: sendState), "Could not deliver")
            XCTAssertEqual(OutgoingReceipt(settlement: .accepted(at: atDate), legacyCursorAt: atDate).word(sendState: sendState), "Delivered")
            XCTAssertEqual(OutgoingReceipt(settlement: .unknown, legacyCursorAt: atDate).word(sendState: sendState), sendState,
                           "a read cursor alone is no receipt")
            XCTAssertEqual(OutgoingReceipt(settlement: .accepted(at: atDate), explicitConsume: proven).word(sendState: sendState), "Read")
            XCTAssertEqual(OutgoingReceipt(settlement: .pending, explicitConsume: proven).word(sendState: sendState), sendState,
                           "no consume without acceptance")
        }
    }

    // MARK: Recipient

    private func thread(_ id: String = "dm_unit", participants: [[String: Any]]) -> [String: Any] {
        ["id": id, "participants": participants]
    }

    func testRecipientIDComesFromTheConversationRecord() {
        let threads = [thread(participants: [["agent_name": "unit-sender", "agent_id": "a_unit_person"],
                                             ["agent_name": "unit-recipient", "agent_id": "a_unit_A"]]),
                       thread("dm_other", participants: [["agent_name": "unit-sender", "agent_id": "a_unit_person"],
                                                         ["agent_name": "unit-recipient", "agent_id": "a_unit_B"]])]
        XCTAssertEqual(OutgoingRecipient.resolve(threads: threads, threadID: "dm_unit", name: "unit-recipient", sender: "unit-sender"),
                       recipient)
        XCTAssertNil(OutgoingRecipient.resolve(threads: threads, threadID: nil, name: "unit-recipient", sender: "unit-sender"))
        XCTAssertNil(OutgoingRecipient.resolve(threads: threads, threadID: "dm_missing", name: "unit-recipient", sender: "unit-sender"))
        XCTAssertNil(OutgoingRecipient.resolve(threads: threads, threadID: "dm_unit", name: "unit-echoed", sender: "unit-sender"))
    }

    func testNoComparableRecipientIDResolvesNothing() {
        let me: [String: Any] = ["agent_name": "unit-sender", "agent_id": "a_unit_person"]
        let cases: [[[String: Any]]] = [
            [me, ["agent_name": "unit-recipient"]],
            [me, ["agent_name": "unit-recipient", "agent_id": ""]],
            [["agent_name": "unit-sender"], ["agent_name": "unit-recipient", "agent_id": "a_unit_A"]],
            [me, ["agent_name": "unit-recipient", "agent_id": "a_unit_person"]],
            [me, ["agent_name": "unit-recipient", "agent_id": "a_unit_A"], ["agent_name": "unit-third", "agent_id": "a_unit_third"]],
        ]
        for participants in cases {
            XCTAssertNil(OutgoingRecipient.resolve(threads: [thread(participants: participants)], threadID: "dm_unit",
                                                   name: "unit-recipient", sender: "unit-sender"), "\(participants)")
        }
    }

    // MARK: Binding

    func testHistoryRowBindsOnlyByTheServersAuthorID() {
        XCTAssertNotNil(binding())
        XCTAssertNil(binding(authorID: ""), "no author ID: never the name or `mine`")
        XCTAssertNil(binding(authorID: "a_unit_other_person"), "another or recreated sender agent")
        XCTAssertNil(binding(signedIn: .some(nil)), "no proven person signed in")
        XCTAssertNil(binding(signedIn: OutgoingAuthor(personID: "a_unit_other_person", workspaceID: "unit-workspace",
                                                      server: "https://unit.example")))
        XCTAssertNil(OutgoingAuthor(personID: "", workspaceID: "unit-workspace", server: "https://unit.example"))
        XCTAssertNil(OutgoingAuthor(personID: "a_unit_person", workspaceID: "", server: "https://unit.example"))
        XCTAssertNil(OutgoingAuthor(personID: "a_unit_person", workspaceID: "unit-workspace", server: ""))
    }

    func testASendRecordBindsInItsOwnIdentityGeneration() throws {
        let sent = OutgoingSendRecord(author: author, session: 1, deliveryID: "d_unit", recipientAgentID: "a_unit_A")
        let bound = try XCTUnwrap(binding(sent: sent, authorID: ""))
        XCTAssertEqual(bound.delivery, "d_unit")
        XCTAssertNotNil(binding(sent: sent), "the history row's author ID agrees")
        XCTAssertNil(binding(sent: sent, authorID: "a_unit_other_person"), "the server names another author")
        XCTAssertNil(binding(session: 2, sent: sent, authorID: ""), "recorded in another generation")
        let otherServer = OutgoingAuthor(personID: "a_unit_person", workspaceID: "unit-workspace", server: "https://other.example")
        XCTAssertNil(binding(signedIn: otherServer, sent: sent, authorID: ""), "another server")
        let otherWorkspace = OutgoingAuthor(personID: "a_unit_person", workspaceID: "unit-workspace-2", server: "https://unit.example")
        XCTAssertNil(binding(signedIn: otherWorkspace, sent: sent, authorID: ""), "another workspace")
        var echoed = sent
        echoed.recipientAgentID = "a_unit_echoed"
        XCTAssertNil(binding(sent: echoed, authorID: ""), "the send's answer named another recipient")
    }

    func testTheSendAnswerIsRecordedOnlyForThePersonItRanAs() throws {
        let answer: [String: Any] = ["message": ["id": "m_unit_1", "agent_id": "a_unit_person"],
                                     "delivery": ["id": "d_unit", "agent_id": "a_unit_A"]]
        let recorded = try XCTUnwrap(OutgoingSendRecord.record(answer: answer, author: author, session: 3))
        XCTAssertEqual(recorded.messageID, "m_unit_1")
        XCTAssertEqual(recorded.record, OutgoingSendRecord(author: author, session: 3, deliveryID: "d_unit", recipientAgentID: "a_unit_A"))
        let bare = try XCTUnwrap(OutgoingSendRecord.record(answer: ["message": ["id": "m_unit_1"]], author: author, session: 3))
        XCTAssertNil(bare.record.deliveryID, "no delivery named: message and recipient must suffice")
        XCTAssertNil(OutgoingSendRecord.record(answer: ["message": ["id": "m_unit_1", "agent_id": "a_unit_other_person"]],
                                               author: author, session: 3), "the answer names another sender")
        XCTAssertNil(OutgoingSendRecord.record(answer: ["delivery": ["id": "d_unit"]], author: author, session: 3), "no message ID")
    }

    func testTheRowMustBeTheDeliveryTheSendNamed() throws {
        let sent = OutgoingSendRecord(author: author, session: 1, deliveryID: "d_unit")
        let bound = try XCTUnwrap(binding(sent: sent))
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([row()]), for: bound).settlement, .accepted(at: atDate))
        var other = row()
        other["id"] = "d_unit_other"
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([other]), for: bound), .unknown)
        other["id"] = nil
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([other]), for: bound), .unknown)
    }

    // MARK: Recipient kind

    func testOnlyAnExplicitAgentTypeIsAnAgent() {
        XCTAssertTrue(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient", "type": "agent"])))
        XCTAssertTrue(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient", "type": "Agent"])))
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient"])), "no type")
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient", "type": ""])))
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient", "type": "service"])))
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(RelayAgent(relay: ["name": "unit-recipient", "type": "human"])))
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(nil), "no record")
        XCTAssertFalse(OutgoingReceiptBinding.isTypedAgent(RelayAgent(conversation: ["participants": [["agent_name": "unit-recipient"]]])),
                       "a conversation snapshot states no type")
    }

    // MARK: Which row

    func testARowWithoutItsOwnIDSaysNothing() throws {
        let bound = try XCTUnwrap(binding())
        var noID = rowWith(id: "d_unit")
        noID["id"] = nil
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([noID]), for: bound), .unknown, "accepted_at but no id")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([noID]), for: bound).word(sendState: "Sent"), "Sent")
        var emptyID = rowWith(id: "")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([emptyID]), for: bound), .unknown, "an empty id")
        emptyID["id"] = 7
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([emptyID]), for: bound), .unknown, "a non-text id")
        // Consume evidence naming an empty delivery, on a row with an empty id.
        var consumed = rowWith(id: "")
        consumed["settlement"] = evidence("native_accepted", ["delivery_id": ""])
        consumed["explicit_consume"] = evidence("explicit_consume", ["delivery_id": ""])
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([consumed]), for: bound).word(sendState: "Sent"), "Sent")
        // A row with an id, pinned, is unaffected.
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one")]), for: bound, pinnedDelivery: "d_one")
                       .settlement, .accepted(at: atDate))
    }

    private func rowWith(id: String, agentID: String = "a_unit_A", accepted: Bool = true) -> [String: Any] {
        var chosen = row(id: agentID, name: agentID == "a_unit_A" ? "unit-recipient" : "unit-other",
                         state: accepted ? "delivered" : "queued", accepted: accepted)
        chosen["id"] = id
        return chosen
    }

    func testWithoutANamedDeliveryOnlyASingleRowDecides() throws {
        let bound = try XCTUnwrap(binding())
        let one = OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one")]), for: bound)
        XCTAssertEqual(one.settlement, .accepted(at: atDate))
        XCTAssertEqual(one.deliveryID, "d_one", "the row is recorded with the receipt")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one"), rowWith(id: "d_two", accepted: false)]),
                                              for: bound), .unknown, "one accepted, one queued: no row is picked")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one"), rowWith(id: "d_two")]),
                                              for: bound), .unknown, "both accepted: still ambiguous")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one"), rowWith(id: "d_two", agentID: "a_unit_other")]),
                                              for: bound).settlement, .accepted(at: atDate), "another recipient's row is not a candidate")
    }

    func testANamedDeliverySelectsItsRow() throws {
        let bound = try XCTUnwrap(binding(sent: OutgoingSendRecord(author: author, session: 1, deliveryID: "d_named")))
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_named"), rowWith(id: "d_two", accepted: false)]),
                                              for: bound).settlement, .accepted(at: atDate))
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_named", accepted: false), rowWith(id: "d_two")]),
                                              for: bound).settlement, .pending, "the named row decides, not the accepted one")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_two")]), for: bound), .unknown, "named row absent")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_named", agentID: "a_unit_other")]), for: bound),
                       .unknown, "the named row is another recipient's")
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_named"), rowWith(id: "d_named")]), for: bound),
                       .unknown, "the named ID twice")
    }

    func testAPinnedRowCannotFlipToAnother() throws {
        let bound = try XCTUnwrap(binding())
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_two")]), for: bound, pinnedDelivery: "d_one"),
                       .unknown)
        XCTAssertEqual(OutgoingReceipt.decode(deliveries: answer([rowWith(id: "d_one"), rowWith(id: "d_two")]), for: bound,
                                              pinnedDelivery: "d_one").deliveryID, "d_one")
    }

    func testStaleAnswersAreDropped() throws {
        let captured = try XCTUnwrap(binding(session: 4))
        XCTAssertTrue(OutgoingReceiptBinding.applies(captured, now: binding(session: 4)))
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 5)), "generation N applied at N+1")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 4, live: false)), "signed out meanwhile")
        let otherWorkspace = OutgoingAuthor(personID: "a_unit_person", workspaceID: "unit-workspace-2", server: "https://unit.example")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 4, signedIn: otherWorkspace)), "another workspace")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 4, selected: "conversation:unit-other")),
                       "another conversation open")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 4, thread: "dm_unit_2")))
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(session: 4, message: "m_unit_2")), "a newer message")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(
            session: 4, recipient: OutgoingRecipient(name: "unit-recipient", agentID: "a_unit_B"))), "another recipient ID")
        XCTAssertFalse(OutgoingReceiptBinding.applies(captured, now: binding(
            session: 4, sent: OutgoingSendRecord(author: author, session: 4, deliveryID: "d_unit"))),
                       "a delivery ID learned since")
    }

    func testNothingToLookUpHasNoBinding() {
        XCTAssertNil(binding(message: nil), "no server ID yet")
        XCTAssertNil(binding(thread: nil), "no relay conversation yet")
        XCTAssertNil(binding(recipient: .some(nil)), "no immutable recipient ID: no name fallback")
        XCTAssertNil(binding(recipient: OutgoingRecipient(name: "unit-echoed", agentID: "a_unit_echoed")))
        XCTAssertNil(binding(recipient: OutgoingRecipient(name: "unit-recipient", agentID: "a_unit_person")),
                     "the recipient cannot be the sending person")
        let channel = RelayAgent(channel: ["name": "unit-channel"], joined: true)
        XCTAssertNil(binding(selected: channel.id, agent: channel), "a channel has no single recipient")
    }

    // MARK: A fresh answer replaces the stored receipt

    func testAFreshAnswerReplacesTheStoredReceiptDownwardToo() throws {
        let bound = try XCTUnwrap(binding())
        let proven = try XCTUnwrap(ExplicitConsume(
            settlement: try XCTUnwrap(RecordedDeliveryEvidence(evidence("native_accepted"))),
            consume: try XCTUnwrap(RecordedDeliveryEvidence(evidence("explicit_consume"))),
            messageID: "m_unit_1", recipientAgentID: "a_unit_A", deliveryID: "d_unit"))
        let read = OutgoingReceipt(settlement: .accepted(at: atDate), explicitConsume: proven, deliveryID: "d_unit")
        let accepted = OutgoingReceipt(settlement: .accepted(at: atDate), deliveryID: "d_unit")

        // Consume evidence gone (or redacted to null): Accepted, not Read.
        var redacted = rowWith(id: "d_unit")
        redacted["explicit_consume"] = NSNull()
        let afterRedaction = try XCTUnwrap(OutgoingReceipt.applying(answer([redacted]), for: bound, kept: read))
        XCTAssertEqual(afterRedaction.word(sendState: "Sent"), "Delivered")
        // accepted_at gone: the send state.
        let afterRemoval = try XCTUnwrap(OutgoingReceipt.applying(answer([rowWith(id: "d_unit", accepted: false)]), for: bound, kept: accepted))
        XCTAssertEqual(afterRemoval.settlement, .pending)
        XCTAssertEqual(afterRemoval.word(sendState: "Sent"), "Sent")
        // The pinned row gone, or another single row in its place: unknown,
        // the pin kept so the other row never takes over.
        for rows in [[], [rowWith(id: "d_other")], [rowWith(id: "d_unit"), rowWith(id: "d_unit")]] {
            let withdrawn = try XCTUnwrap(OutgoingReceipt.applying(answer(rows), for: bound, kept: accepted))
            XCTAssertEqual(withdrawn.settlement, .unknown)
            XCTAssertEqual(withdrawn.deliveryID, "d_unit")
            XCTAssertEqual(withdrawn.word(sendState: "Sent"), "Sent")
            XCTAssertEqual(OutgoingReceipt.applying(answer([rowWith(id: "d_other")]), for: bound, kept: withdrawn)?.settlement,
                           .unknown, "still pinned")
        }
        // Not an answer for this message: nothing changes.
        XCTAssertEqual(OutgoingReceipt.applying(answer([rowWith(id: "d_unit", accepted: false)], message: "m_unit_2"),
                                                for: bound, kept: read), read)
        XCTAssertEqual(OutgoingReceipt.applying("unavailable", for: bound, kept: read), read)
        XCTAssertEqual(OutgoingReceipt.applying(["message_id": "m_unit_1"], for: bound, kept: read), read)
        // Nothing stored and nothing usable: nothing to store.
        XCTAssertNil(OutgoingReceipt.applying(answer([]), for: bound, kept: nil))
    }

    // MARK: An absent or unrecognised state

    func testAnAbsentOrUnrecognisedStateNeitherGrantsNorWithdraws() throws {
        let bound = try XCTUnwrap(binding())
        let proven = try XCTUnwrap(ExplicitConsume(
            settlement: try XCTUnwrap(RecordedDeliveryEvidence(evidence("native_accepted"))),
            consume: try XCTUnwrap(RecordedDeliveryEvidence(evidence("explicit_consume"))),
            messageID: "m_unit_1", recipientAgentID: "a_unit_A", deliveryID: "d_unit"))
        let read = OutgoingReceipt(settlement: .accepted(at: atDate), explicitConsume: proven, deliveryID: "d_unit")
        let accepted = OutgoingReceipt(settlement: .accepted(at: atDate), deliveryID: "d_unit")
        var stateless = rowWith(id: "d_unit")
        stateless["state"] = nil
        var mystery = rowWith(id: "d_unit")
        mystery["state"] = "mystery"
        let label = { (receipt: OutgoingReceipt?) in receipt?.word(sendState: "Sent") ?? "Sent" }

        XCTAssertEqual(label(OutgoingReceipt.applying(answer([stateless]), for: bound, kept: accepted)), "Delivered")
        XCTAssertEqual(label(OutgoingReceipt.applying(answer([mystery]), for: bound, kept: read)), "Read")
        // A recognised update still withdraws.
        XCTAssertEqual(label(OutgoingReceipt.applying(answer([rowWith(id: "d_unit", accepted: false)]), for: bound, kept: accepted)), "Sent")
        var consumeRemoved = rowWith(id: "d_unit")
        consumeRemoved["explicit_consume"] = NSNull()
        XCTAssertEqual(label(OutgoingReceipt.applying(answer([consumeRemoved]), for: bound, kept: read)), "Delivered")
        // A first answer is never granted by it, accepted_at or not.
        XCTAssertNil(OutgoingReceipt.applying(answer([mystery]), for: bound, kept: nil))
        XCTAssertNil(OutgoingReceipt.applying(answer([stateless]), for: bound, kept: nil))
        XCTAssertEqual(label(OutgoingReceipt.applying(answer([mystery]), for: bound, kept: nil)), "Sent")
        // A row without its own id is never the matched row (C): on a first
        // answer it grants nothing; with a pin it cannot stand in for the
        // pinned row, so the answer reads as the pinned row missing, which
        // withdraws to the send state and keeps the pin.
        var noID = mystery
        noID["id"] = nil
        XCTAssertNil(OutgoingReceipt.applying(answer([noID]), for: bound, kept: nil))
        var acceptedNoID = rowWith(id: "d_unit")
        acceptedNoID["id"] = nil
        XCTAssertNil(OutgoingReceipt.applying(answer([acceptedNoID]), for: bound, kept: nil))
        let withdrawn = OutgoingReceipt.applying(answer([noID]), for: bound, kept: accepted)
        XCTAssertEqual(withdrawn?.settlement, .unknown)
        XCTAssertEqual(withdrawn?.deliveryID, "d_unit")
        XCTAssertEqual(label(withdrawn), "Sent")
        // A dead-lettered status is recognised whatever the state says.
        var dead = rowWith(id: "d_unit", accepted: false)
        dead["state"] = nil
        dead["status"] = "dead_lettered"
        XCTAssertEqual(OutgoingReceipt.applying(answer([dead]), for: bound, kept: accepted)?.settlement, .failed)
    }

    // MARK: Hints

    func testADeliveryEventIsOnlyARequeryHint() throws {
        let held = try XCTUnwrap(binding())
        var receipts: [OutgoingReceiptBinding: OutgoingReceipt] = [:]
        for status in ["acked", "delivered", "replied", "failed", "consumed"] {
            XCTAssertEqual(OutgoingReceiptHint.requery(messageID: "m_unit_1", claimedStatus: status, held: held), "m_unit_1")
        }
        XCTAssertNil(OutgoingReceiptHint.requery(messageID: "m_unit_2", claimedStatus: "acked", held: held))
        XCTAssertNil(OutgoingReceiptHint.requery(messageID: "m_unit_1", claimedStatus: "acked", held: nil))
        XCTAssertTrue(receipts.isEmpty, "a hint stores nothing; only a durable answer can")
        XCTAssertEqual(receipts[held] ?? .unknown, .unknown)
        receipts[held] = OutgoingReceipt.decode(deliveries: answer([row()]), for: held)
        XCTAssertEqual(receipts[held]?.settlement, .accepted(at: atDate))
    }
}
