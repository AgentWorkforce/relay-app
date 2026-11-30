import Foundation

/// How a delivery note reads.
public enum DeliveryTone: Equatable, Sendable {
    case delivered
    case waiting
    case failed
    case unknown
}

/// What the composer says about a recipient and a message sent to it. The
/// message's state is what Relaycast holds for it (`roster.get` with its
/// id); the recipient's liveness is only a hint shown beside it. Neither
/// host handoff nor pickup proves native input acceptance or explicit read.
public enum MessageDelivery {
    /// Keep the best evidence for one message when a delayed roster read
    /// reports an earlier stage. The caller must first match the message ID.
    public static func advanced(_ previous: MessageState?, observed: MessageState?) -> MessageState? {
        guard let observed else { return previous }
        // A later name lookup can miss after a recipient rename. It says
        // nothing about the already-sent message's immutable recipient.
        if observed == .noSuchAgent { return previous }
        guard let previous else { return observed }
        if previous == .noSuchAgent { return previous }
        // Core overlays Claude's temporary approval hold on picked_up and
        // clears it back to picked_up after approval. The old contract has
        // no revision with which to order those two observations.
        if previous == .pickedUp && observed == .heldForApproval { return observed }
        func rank(_ state: MessageState) -> Int {
            switch state {
            case .queued: 0
            case .delivered: 1
            case .heldForApproval: 2
            case .pickedUp: 3
            case .noSuchAgent: 4
            }
        }
        return rank(observed) >= rank(previous) ? observed : previous
    }

    /// The note after a send. `recipient` is the latest lookup, for why a
    /// message is queued.
    public static func note(_ state: MessageState?, recipient: Recipient?) -> (text: String, tone: DeliveryTone) {
        switch state {
        case nil: return ("Sent — delivery unknown", .unknown)
        case .queued?:
            return recipient?.agent?.liveness == .offline
                ? ("Queued — recipient last reported offline", .waiting)
                : ("Queued — not yet handed to the agent", .waiting)
        case .delivered?: return ("Handed to recipient host — input acceptance unknown", .waiting)
        case .pickedUp?: return ("No longer pending—read unknown", .unknown)
        case .heldForApproval?: return ("Held for approval in Claude Code", .waiting)
        case .noSuchAgent?: return ("No such agent", .failed)
        }
    }

    /// Whether a message to `recipient` would wait for an agent that is not
    /// running.
    public static func queues(_ recipient: Recipient?) -> Bool {
        recipient?.known == true && recipient?.agent?.liveness == .offline
    }

    /// The inline warning before a send. Nothing when the roster of the
    /// workspace messages go to cannot be read.
    public static func warning(for recipient: Recipient) -> String? {
        guard recipient.known else { return nil }
        guard let agent = recipient.agent else { return "No agent has this name or address." }
        return agent.liveness == .offline ? "@\(agent.name) was last reported offline. Queue anyway?" : nil
    }

    /// Whether a reply is expected, and when the recipient was last seen.
    public static func replyNote(for recipient: Recipient, sentMessage: Bool = false, now: Date = Date()) -> String? {
        guard recipient.known else { return nil }
        guard let agent = recipient.agent else {
            return sentMessage ? "Recipient lookup changed — reply status unknown." : "No such agent — no reply is expected."
        }
        let seen = agent.lastSeenMs.map { ", last seen \(RelativeTime.string(milliseconds: $0, relativeTo: now))" } ?? ""
        switch agent.liveness {
        case .live: return "Relay sees agent\(seen) — harness readiness unknown."
        case .idle: return "Relay sees idle agent\(seen) — harness readiness unknown."
        case .offline: return "Recipient last reported offline\(seen) — reply timing unknown."
        }
    }
}

extension Liveness {
    /// Whether it is running now.
    public var isRunning: Bool { self == .live || self == .idle }
}
