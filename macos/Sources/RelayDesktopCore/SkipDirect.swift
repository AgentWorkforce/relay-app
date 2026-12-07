import Foundation

/// Home's conversation with Skip: the signed-in person's direct messages
/// with the Skip lead on Agent Relay, the same conversation Skip and the
/// person's other devices show. History is the relay's (`messages.history`),
/// so it survives restarts; sends are `messages.send` as the person.
///
/// What this keeps is only what the relay does not list yet: a message on
/// its way, one the relay took under an id its history does not list yet,
/// and one whose send was lost on the way, which may have arrived. A lost
/// send has no id to match, so it stays until the person dismisses it or
/// sends it again by hand: a message with the same text could be another
/// one, sent from another device. Each belongs to the person, workspace and site
/// it was sent for; another one starts empty. `gtk/src/models/skip_direct.rs`
/// keeps the same, rule for rule.
public struct SkipDirect: Equatable {
    /// The Skip lead's stable name on the relay: Skip.app messages the same
    /// name, so both show one conversation.
    public static let endpoint = "skip"

    /// Whether a failed send certainly never reached the relay: the core or
    /// Relaycast refused it as made, or the core refused it as meant for an
    /// account no longer signed in (`conflict`, before reaching Relaycast).
    /// Anything else (the core went away, a
    /// timeout, Relaycast failing on its side) may have delivered it.
    public static func neverSent(kind: String) -> Bool {
        [
            "parse_error", "invalid_request", "method_not_found", "invalid_params",
            "bridge_version_mismatch", "rate_limited", "handshake_required", "not_signed_in",
            "refused", "relaycast_refused", "unauthorized", "plan_limit_exceeded", "not_found", "conflict",
        ].contains(kind)
    }

    public enum State: Equatable {
        /// The relay lists it.
        case listed
        /// Sent, and not answered yet.
        case sending
        /// The relay took it; its history does not list it yet.
        case sent
        /// The send was lost on the way: it may have reached Skip.
        case unconfirmed
    }

    /// One message as Home shows it.
    public struct Line: Equatable, Identifiable {
        public let id: String
        public let text: String
        public let mine: Bool
        public let state: State
    }

    /// A send of the person's that the relay does not list yet.
    public struct Outgoing: Equatable {
        public let token: Int
        public let text: String
        public var state: State
        public var messageId: String?
    }

    /// Whose conversation this is: `site|person|workspace`.
    public private(set) var owner: String
    public private(set) var outgoing: [Outgoing] = []
    private var tokens = 0

    public init(owner: String = "") {
        self.owner = owner
    }

    /// Starts over for another person, workspace or site; true when it did.
    /// An answer to a send from before is then dropped (`owner` differs).
    @discardableResult
    public mutating func follow(_ owner: String) -> Bool {
        guard owner != self.owner else { return false }
        // Tokens are never reused, even for an owner signed in again: a
        // late answer to a send from before (A, then B, then A again) never
        // settles a send made since.
        let tokens = self.tokens
        self = SkipDirect(owner: owner)
        self.tokens = tokens
        return true
    }

    public var isSending: Bool { outgoing.contains { $0.state == .sending } }

    /// Starts sending `text`: its token, or nil when there is nothing to
    /// send or a send is still on its way.
    public mutating func begin(_ text: String) -> Int? {
        let body = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !body.isEmpty, !isSending else { return nil }
        tokens += 1
        outgoing.append(Outgoing(token: tokens, text: body, state: .sending))
        return tokens
    }

    /// What became of a send.
    public enum Outcome: Equatable {
        /// The relay took it, under this id when it said. Without an id it
        /// is not kept: the relay has it, and its history shows it.
        case sent(String?)
        /// It certainly never reached the relay: the text goes back to the
        /// composer.
        case rejected
        /// It may have reached the relay: kept, marked as not confirmed,
        /// until the person dismisses it or sends it again by hand; a read
        /// never settles it. Never sent again on its own.
        case unknown
    }

    /// The send `token` for `owner` was answered. Returns the text to put
    /// back in the composer, for a send that was refused.
    public mutating func answered(_ token: Int, owner: String, _ outcome: Outcome) -> String? {
        guard owner == self.owner, let index = outgoing.firstIndex(where: { $0.token == token }) else { return nil }
        switch outcome {
        case .sent(let id?):
            outgoing[index].state = .sent
            outgoing[index].messageId = id
        case .sent(nil):
            outgoing.remove(at: index)
        case .rejected:
            return outgoing.remove(at: index).text
        case .unknown:
            outgoing[index].state = .unconfirmed
        }
        return nil
    }

    /// A history read for `owner` listed `listed`: a send the relay took is
    /// no longer kept once its id is listed. A lost send is never settled
    /// by a read.
    public mutating func read(_ listed: [DirectMessage], owner: String) {
        guard owner == self.owner else { return }
        let ids = Set(listed.map(\.id))
        outgoing.removeAll { send in send.messageId.map(ids.contains) ?? false }
    }

    /// The person chose to send a lost message again, or to dismiss it: it
    /// leaves the conversation, and its text is returned for the composer.
    public mutating func retract(_ token: Int) -> String? {
        guard let index = outgoing.firstIndex(where: { $0.token == token && $0.state == .unconfirmed }) else { return nil }
        return outgoing.remove(at: index).text
    }

    /// The history and then what it does not list yet, oldest first.
    public func lines(_ listed: [DirectMessage]) -> [Line] {
        listed.map { Line(id: $0.id, text: $0.text, mine: $0.mine, state: .listed) }
            + outgoing.map { Line(id: "outgoing-\($0.token)", text: $0.text, mine: true, state: $0.state) }
    }

    /// `text` put back into a composer holding `draft`: on its own in an
    /// empty one, else before what is there, so neither is lost.
    public static func restored(_ text: String, into draft: String) -> String {
        let kept = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        return kept.isEmpty ? text : "\(text) \(kept)"
    }

    /// Whether the person's message is the last one listed: Skip has not
    /// answered it yet.
    public static func awaitingReply(_ listed: [DirectMessage]) -> Bool {
        listed.last?.mine == true
    }

    /// The token of an outgoing line, by its `Line.id`.
    public static func token(of lineID: String) -> Int? {
        lineID.hasPrefix("outgoing-") ? Int(lineID.dropFirst("outgoing-".count)) : nil
    }
}
