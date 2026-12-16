import Foundation

/// What the sender-side delivery contract says about an outgoing direct
/// message, beyond its confirmed send state ("Sent", or "Queued" for a
/// desktop continuation; see `RelayAgent.sentStateLabel`).
///
/// The source is Relaycast's `GET /v1/messages/{id}/deliveries`: the
/// sender's view of every recipient's durable delivery row. Software
/// acceptance (`accepted_at`) shows as "Delivered" with its time. "Read"
/// shows the time the consume was recorded, and means only that the
/// recipient agent's adapter attested an explicit consume action for this
/// exact delivery; it is not a statement that a human read anything.
/// Nothing else in the row stands for either: `state: consumed` is the
/// recipient's software acking it, `read_at` is a conversation read cursor
/// (an ack sets it too), `replied` is a linked reply, and `delivered_at` is
/// a host's socket write.
struct OutgoingReceipt: Equatable, Sendable {
    enum Settlement: Equatable, Sendable {
        /// No usable evidence: none yet, a failed, offline or unavailable
        /// lookup, or an answer that does not match the binding exactly.
        case unknown
        /// The recipient's row exists but has not been accepted (`state:
        /// queued`, including a bare socket write with no `accepted_at`).
        case pending
        /// The intended recipient's software accepted the message.
        case accepted(at: Date)
        /// The recipient's delivery failed or was dead-lettered.
        case failed
    }

    var settlement: Settlement = .unknown
    /// The row's `read_at`: a legacy conversation cursor, also set by an ack.
    /// Kept for what it is; never shown as delivery or read.
    var legacyCursorAt: Date?
    /// Proven explicit consume evidence for an agent recipient; see
    /// `ExplicitConsume`. Only set together with acceptance.
    var explicitConsume: ExplicitConsume?
    /// The `id` of the row this receipt was read from.
    var deliveryID: String?

    static let unknown = OutgoingReceipt()

    /// Nothing more will change: consumed or failed, or accepted for a
    /// recipient that can never show an explicit consume (not known to be
    /// an agent). An agent's accepted row may still gain one.
    func settled(recipientIsAgent: Bool) -> Bool {
        switch settlement {
        case .failed: return true
        case .accepted: return explicitConsume != nil || !recipientIsAgent
        case .unknown, .pending: return false
        }
    }

    /// What a binding holds after a fresh answer (the newest-issued lookup,
    /// binding intact) while it held `kept`; nil for nothing.
    ///
    /// The answer replaces the stored receipt, downward too: without
    /// `accepted_at` the row is no longer Accepted, without matching consume
    /// evidence (removed, null or redacted) it is no longer Read. An answer
    /// for this message whose pinned row is gone or ambiguous withdraws the
    /// receipt to unknown (the send state) and keeps the pin, so another row
    /// can never take over. An answer that is not one for this message
    /// (another or no `message_id`, malformed), or whose matched row has an
    /// absent or unrecognised `state`, changes nothing.
    static func applying(_ data: Any, for binding: OutgoingReceiptBinding, kept: OutgoingReceipt?) -> OutgoingReceipt? {
        applying(data, to: binding.target, kept: kept)
    }

    static func applying(_ data: Any, to target: OutgoingReceiptTarget, kept: OutgoingReceipt?) -> OutgoingReceipt? {
        let decoded = decode(deliveries: data, to: target, pinnedDelivery: kept?.deliveryID)
        if decoded.settlement != .unknown { return decoded }
        // The row was matched but its `state` is absent or not one the
        // contract defines (queued, delivered, consumed, replied, failed;
        // or a dead-lettered `status`): it grants nothing and withdraws
        // nothing. Every recognised state decodes to a settlement.
        if decoded.deliveryID != nil { return kept }
        guard let kept, isAnswer(data, for: target) else { return kept }
        return OutgoingReceipt(deliveryID: kept.deliveryID)
    }

    /// Whether `data` is a deliveries answer for exactly `target.message`.
    private static func isAnswer(_ data: Any, for target: OutgoingReceiptTarget) -> Bool {
        guard let data = data as? [String: Any] else { return false }
        return data["message_id"] as? String == target.message && data["deliveries"] is [[String: Any]]
    }

    /// The wording under an outgoing message: "Delivered 14:02" for an
    /// accepted row, "Delivered 14:02 · Read 14:05" once an explicit consume
    /// is proven on it, and "Could not deliver" for a failed row. A row not
    /// accepted yet keeps the confirmed send state. Without evidence the
    /// send state says so: "Sent · delivery unknown", never "Read".
    /// A time on another day than `sentAt` carries its date.
    func label(sendState: String, sentAt: Date? = nil) -> String {
        switch settlement {
        case .accepted(let at):
            let delivered = "Delivered \(Self.time(at, sentAt: sentAt))"
            guard let explicitConsume else { return delivered }
            return "\(delivered) · Read \(Self.time(explicitConsume.consume.recordedAt, sentAt: sentAt))"
        case .failed: return "Could not deliver"
        case .pending: return sendState
        case .unknown: return "\(sendState) · delivery unknown"
        }
    }

    /// The hour and minute as the device writes them, after the day when it
    /// is not the day the message was sent.
    static func time(_ date: Date, sentAt: Date?) -> String {
        let time = date.formatted(.dateTime.hour().minute())
        guard let sentAt, !Calendar.current.isDate(date, inSameDayAs: sentAt) else { return time }
        return "\(date.formatted(.dateTime.month(.abbreviated).day())) \(time)"
    }

    /// How long to wait before asking again about a row still on screen: a
    /// recent message often gains its receipt soon, an old one rarely.
    static func recheckDelay(sentAt: Date?, now: Date = Date()) -> TimeInterval {
        guard let sentAt, now.timeIntervalSince(sentAt) < 3600 else { return 300 }
        return 30
    }

    /// Decodes the deliveries answer (`data` of the response) for `binding`.
    /// It counts only when the answer is for exactly `binding.message` and
    /// holds exactly one row whose `agent_id` is the intended recipient's
    /// immutable ID: the one whose `id` is the delivery the send's answer
    /// named (or `pinnedDelivery`), else the recipient's only row. A row
    /// under the recipient's name with any other or no
    /// ID makes the answer ambiguous; rows for other IDs (the sender, an
    /// echoed identity, other recipients) are not this recipient's.
    /// Acceptance needs both an accepted state (`delivered`, `consumed` or
    /// `replied`) and a readable `accepted_at`. An explicit consume needs
    /// acceptance, a recipient known to be an agent, and well-formed,
    /// matching `settlement` and `explicit_consume` evidence (Relaycast
    /// delivery settlement v1); anything less is simply not a consume.
    static func decode(deliveries data: Any, for binding: OutgoingReceiptBinding,
                       pinnedDelivery: String? = nil) -> OutgoingReceipt {
        decode(deliveries: data, to: binding.target, pinnedDelivery: pinnedDelivery)
    }

    static func decode(deliveries data: Any, to target: OutgoingReceiptTarget,
                       pinnedDelivery: String? = nil) -> OutgoingReceipt {
        guard let data = data as? [String: Any],
              let messageID = data["message_id"] as? String, messageID == target.message,
              let rows = data["deliveries"] as? [[String: Any]] else { return .unknown }
        let recipient = target.recipient
        var mine: [[String: Any]] = []
        for row in rows {
            let id = row["agent_id"] as? String ?? ""
            if !id.isEmpty, id == recipient.agentID { mine.append(row); continue }
            if (row["agent_name"] as? String) == recipient.name { return .unknown }
        }
        // The delivery the send named, or the row an earlier answer was read
        // from, selects exactly one of the recipient's rows. Without either,
        // the recipient must have exactly one row: of two or more (a retried
        // delivery, say) none is picked.
        let candidates = (target.delivery ?? pinnedDelivery).map { named in
            mine.filter { ($0["id"] as? String) == named }
        } ?? mine
        // A row without its own non-empty `id` cannot be pinned, so it is not
        // an authoritative row: it says nothing.
        guard candidates.count == 1, let row = candidates.first,
              let deliveryID = row["id"] as? String, !deliveryID.isEmpty else { return .unknown }
        var receipt = OutgoingReceipt()
        receipt.deliveryID = deliveryID
        receipt.legacyCursorAt = date(row["read_at"])
        switch row["state"] as? String {
        case "delivered", "consumed", "replied":
            receipt.settlement = date(row["accepted_at"]).map { .accepted(at: $0) } ?? .pending
        case "queued":
            receipt.settlement = .pending
        case "failed":
            receipt.settlement = .failed
        default:
            receipt.settlement = .unknown
        }
        // A dead-lettered row is failed whatever its state says.
        if (row["status"] as? String) == "dead_lettered" { receipt.settlement = .failed }
        if case .accepted = receipt.settlement, target.recipientIsAgent,
           let deliveryID = row["id"] as? String,
           let settlement = RecordedDeliveryEvidence(row["settlement"]),
           let consume = RecordedDeliveryEvidence(row["explicit_consume"]) {
            receipt.explicitConsume = ExplicitConsume(settlement: settlement, consume: consume, messageID: target.message,
                                                      recipientAgentID: recipient.agentID, deliveryID: deliveryID)
        }
        return receipt
    }

    static func date(_ value: Any?) -> Date? {
        guard let value = value as? String else { return nil }
        return (try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(value))
            ?? (try? Date.ISO8601FormatStyle().parse(value))
    }
}

/// One `RecordedDeliveryEvidence` object of Relaycast delivery settlement v1
/// (`settlement` or `explicit_consume` on a deliveries row). Nil unless every
/// required field has its type: non-empty IDs, adapter and session,
/// readable `observed_at` and `recorded_at`, and `source_at` and
/// `source_authority` both set or both null.
struct RecordedDeliveryEvidence: Equatable, Sendable {
    let messageID: String
    let evidenceID: String
    let kind: String
    let adapter: String
    let sessionID: String
    let turnID: String?
    let deliveryID: String
    let recipientAgentID: String
    let observedAt: Date
    let recordedAt: Date

    init?(_ value: Any?) {
        guard let object = value as? [String: Any] else { return nil }
        func text(_ key: String) -> String? {
            guard let value = object[key] as? String, !value.isEmpty else { return nil }
            return value
        }
        func nullable(_ key: String) -> String?? {
            switch object[key] {
            case nil, is NSNull: return .some(nil)
            case let value as String where !value.isEmpty: return .some(value)
            default: return nil
            }
        }
        guard let messageID = text("message_id"), let evidenceID = text("evidence_id"), let kind = text("kind"),
              let adapter = text("adapter"), let sessionID = text("session_id"),
              let deliveryID = text("delivery_id"), let recipientAgentID = text("recipient_agent_id"),
              let turnID = nullable("turn_id"), let sourceAuthority = nullable("source_authority"),
              let observedAt = OutgoingReceipt.date(object["observed_at"]),
              let recordedAt = OutgoingReceipt.date(object["recorded_at"]) else { return nil }
        let sourceAt = object["source_at"]
        switch (sourceAt, sourceAuthority) {
        case (nil, nil), (is NSNull, nil): break
        case (let at?, _?) where OutgoingReceipt.date(at) != nil: break
        default: return nil
        }
        if let consumeTurn = object["consume_turn_id"], !(consumeTurn is String) || kind != "explicit_consume" { return nil }
        self.messageID = messageID
        self.evidenceID = evidenceID
        self.kind = kind
        self.adapter = adapter
        self.sessionID = sessionID
        self.turnID = turnID
        self.deliveryID = deliveryID
        self.recipientAgentID = recipientAgentID
        self.observedAt = observedAt
        self.recordedAt = recordedAt
    }
}

/// An explicit consume proven by Relaycast delivery settlement v1: the
/// recipient agent's adapter attested an explicit consume action for this
/// exact delivery. It is not a statement that a human read anything. It
/// needs native-acceptance settlement evidence and consume evidence for the
/// same message, recipient agent ID and delivery, from the same adapter,
/// session and turn. Legacy `consumed`, `acked_at`, `read_at`, `replied`,
/// `delivered_at` and injections never make one.
struct ExplicitConsume: Equatable, Sendable {
    let settlement: RecordedDeliveryEvidence
    let consume: RecordedDeliveryEvidence

    init?(settlement: RecordedDeliveryEvidence, consume: RecordedDeliveryEvidence,
          messageID: String, recipientAgentID: String, deliveryID: String) {
        guard settlement.kind == "native_accepted", consume.kind == "explicit_consume",
              [settlement, consume].allSatisfy({
                  $0.messageID == messageID && $0.recipientAgentID == recipientAgentID && $0.deliveryID == deliveryID }),
              settlement.adapter == consume.adapter, settlement.sessionID == consume.sessionID,
              settlement.turnID == consume.turnID else { return nil }
        self.settlement = settlement
        self.consume = consume
    }
}

/// The one agent a direct message was meant for: its Relaycast agent ID
/// (immutable) and its name in the same record.
struct OutgoingRecipient: Hashable, Sendable {
    let name: String
    let agentID: String

    /// The intended recipient of the direct conversation `threadID`, from
    /// the relay's own conversation record (`GET /dm/conversations`
    /// `participants[].agent_id`), never from a send response or message
    /// history, which can echo another identity. Nil unless the thread has
    /// exactly two participants, one the sender and one named `name`, both
    /// with agent IDs, and the two IDs differ.
    static func resolve(threads: [[String: Any]], threadID: String?, name: String, sender: String) -> OutgoingRecipient? {
        guard let threadID, !threadID.isEmpty, !name.isEmpty, !sender.isEmpty, name != sender else { return nil }
        let matching = threads.filter { ($0["id"] as? String) == threadID }
        guard matching.count == 1, let participants = matching[0]["participants"] as? [[String: Any]],
              participants.count == 2 else { return nil }
        let named = { (wanted: String) in participants.filter { ($0["agent_name"] as? String) == wanted } }
        let peers = named(name), selves = named(sender)
        guard peers.count == 1, selves.count == 1,
              let id = peers[0]["agent_id"] as? String, !id.isEmpty,
              let own = selves[0]["agent_id"] as? String, !own.isEmpty, own != id else { return nil }
        return OutgoingRecipient(name: name, agentID: id)
    }
}

/// The one message and recipient a deliveries answer is read for.
struct OutgoingReceiptTarget: Hashable, Sendable {
    let message: String
    let recipient: OutgoingRecipient
    let recipientIsAgent: Bool
    /// The delivery the send's answer named, when known.
    var delivery: String?

    /// The target for a message in an agent's session log, which names its
    /// recipient but not the recipient's ID: the ID is that of the answer's
    /// rows under the name. Unless those rows all have one ID it is empty,
    /// which matches no row.
    static func named(_ name: String, isAgent: Bool, message: String, in data: Any) -> OutgoingReceiptTarget {
        let rows = (data as? [String: Any])?["deliveries"] as? [[String: Any]] ?? []
        let ids = Set(rows.filter { ($0["agent_name"] as? String) == name }.map { $0["agent_id"] as? String ?? "" })
        return OutgoingReceiptTarget(message: message, recipient: OutgoingRecipient(name: name, agentID: ids.count == 1 ? ids.first! : ""),
                                     recipientIsAgent: isAgent)
    }
}

/// The person a message is sent as, by immutable IDs: the person's
/// Relaycast agent ID (`identity.agentId` of the Cloud credential), the
/// Cloud workspace ID and the Relaycast server. A name, a token slot or
/// "whoever is signed in now" is not this.
struct OutgoingAuthor: Hashable, Sendable {
    let personID: String
    let workspaceID: String
    let server: String

    init?(personID: String, workspaceID: String, server: String) {
        guard !personID.isEmpty, !workspaceID.isEmpty, !server.isEmpty else { return nil }
        self.personID = personID
        self.workspaceID = workspaceID
        self.server = server
    }
}

/// What a send through this app recorded for the message it created: the
/// person, workspace and server it ran as, the identity generation, and
/// from the send's answer the delivery ID and recipient agent ID when it
/// named them.
struct OutgoingSendRecord: Hashable, Sendable {
    let author: OutgoingAuthor
    let session: Int
    var deliveryID: String?
    var recipientAgentID: String?

    /// The record for a send's answer, or nil when the answer names another
    /// sender (`message.agent_id`) than the person the send ran as.
    static func record(answer: Any, author: OutgoingAuthor, session: Int) -> (messageID: String, record: OutgoingSendRecord)? {
        guard let messageID = OutgoingMessages.messageID(fromSendResponse: answer),
              let data = answer as? [String: Any] else { return nil }
        let message = data["message"] as? [String: Any] ?? data
        if let sender = message["agent_id"] as? String, sender != author.personID { return nil }
        let delivery = data["delivery"] as? [String: Any]
        let text = { (value: Any?) -> String? in (value as? String).flatMap { $0.isEmpty ? nil : $0 } }
        return (messageID, OutgoingSendRecord(author: author, session: session, deliveryID: text(delivery?["id"]),
                                              recipientAgentID: text(delivery?["agent_id"])))
    }
}

/// Everything a receipt lookup answers for, captured when the request is
/// made. An answer is applied only while the current binding is the same:
/// one for an earlier identity session, another person, workspace or
/// server, conversation, thread, message, delivery or recipient says
/// nothing about what is shown now.
struct OutgoingReceiptBinding: Hashable, Sendable {
    /// `RelayClient.sessionGeneration`: changes with the signed-in identity.
    let session: Int
    /// The person, workspace and server the message was sent as, still
    /// signed in now.
    let author: OutgoingAuthor
    /// The open conversation (`RelayAgent.id`).
    let conversation: String
    /// The relay's direct conversation ID.
    let thread: String
    let message: String
    /// The delivery the send's answer named; the row must be this one.
    let delivery: String?
    let recipient: OutgoingRecipient
    /// The recipient's roster record states `type: "agent"`. Explicit consume
    /// is an agent-adapter attestation; a person, a record with no or another
    /// type, or no record never shows "Read".
    let recipientIsAgent: Bool

    var target: OutgoingReceiptTarget {
        OutgoingReceiptTarget(message: message, recipient: recipient, recipientIsAgent: recipientIsAgent, delivery: delivery)
    }

    /// The binding for an outgoing message in `agent`'s open direct
    /// conversation, or nil when it may not be looked up. The message's
    /// original sender must be the signed-in person (`signedIn`), shown by
    /// either the record of its send through this app in this identity
    /// generation (`sent`), or the server's own author agent ID on the row
    /// (`authorID`) being that person's ID. A name never shows it. Also nil
    /// when signed out or signing out, another conversation is open, for a
    /// channel (no single recipient), with no server ID or relay
    /// conversation yet, with no immutable recipient ID, or when the send's
    /// answer named another recipient.
    static func current(session: Int, live: Bool, signedIn: OutgoingAuthor?, sent: OutgoingSendRecord?,
                        authorID: String, selectedConversation: String?, agent: RelayAgent, threadID: String?,
                        recipient: OutgoingRecipient?, recipientIsAgent: Bool,
                        messageID: String?) -> OutgoingReceiptBinding? {
        guard live, let signedIn, selectedConversation == agent.id, agent.source != .channel,
              let threadID, !threadID.isEmpty, let messageID, !messageID.isEmpty,
              let recipient, recipient.name == agent.name, !recipient.agentID.isEmpty,
              recipient.agentID != signedIn.personID else { return nil }
        if let sent {
            guard sent.author == signedIn, sent.session == session,
                  authorID.isEmpty || authorID == signedIn.personID,
                  sent.recipientAgentID.map({ $0 == recipient.agentID }) ?? true else { return nil }
        } else {
            guard authorID == signedIn.personID else { return nil }
        }
        return OutgoingReceiptBinding(session: session, author: signedIn, conversation: agent.id, thread: threadID,
                                      message: messageID, delivery: sent?.deliveryID, recipient: recipient,
                                      recipientIsAgent: recipientIsAgent)
    }

    /// Whether a roster record positively marks its agent as an agent
    /// (`type: "agent"`). No record, no type, another type or a person: no.
    static func isTypedAgent(_ record: RelayAgent?) -> Bool {
        record?.isTypedAgent == true && record?.isHuman == false
    }

    /// Whether an answer requested under `captured` may be applied now.
    static func applies(_ captured: OutgoingReceiptBinding, now current: OutgoingReceiptBinding?) -> Bool {
        captured == current
    }
}

/// A delivery event (`delivery.delivered`, `.acked`, `.replied`,
/// `.failed`) is a hint only. It can ask for the durable status to be read
/// again and nothing else: the result is a message ID to look up, never a
/// receipt. The iOS app receives no such events today.
enum OutgoingReceiptHint {
    /// The message to look up again, when the hint names the outgoing
    /// message the open binding is for. The event's claimed status is
    /// ignored.
    static func requery(messageID: String?, claimedStatus: String?, held: OutgoingReceiptBinding?) -> String? {
        guard let messageID, let held, messageID == held.message else { return nil }
        return messageID
    }
}
