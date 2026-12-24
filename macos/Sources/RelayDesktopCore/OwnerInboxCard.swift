import Foundation

/// The Inbox card from the desktop design (relay-web
/// `tools/design/desktop/spec`, Part B §1), drawn from what a request
/// carries today: who asked, the actions, the note, the severity, whether
/// it covers one use and when it expires. Fields the design adds (an
/// effect, Explain more, ready answers, a deny label) are not sent yet, so
/// the card leaves them out and the title falls back to the first action.
/// Linux and Windows have the same words in `gtk/src/models/owner_inbox.rs`.
public enum OwnerInboxCardCopy {
    public static let search = "Search requests"
    public static let clearSearch = "Clear search"
    public static let waiting = "Waiting"
    /// An urgent approval past its expiry, in the list.
    public static let expired = "Expired"
    public static let done = "Done"
    public static let nothingWaiting = "Nothing waiting on you"
    public static let nothingWaitingDetail = "To see what you decided, pick Done in the filter."
    public static let nothingDecided = "Nothing decided yet"
    public static func noMatches(_ query: String) -> String { "No matches for \u{201C}\(query)\u{201D}" }
    public static func expires(_ clock: String) -> String { "Expires \(clock)" }
    public static func minutesLeft(_ minutes: Int) -> String { "\(minutes) min left" }
    public static let countsAsDeny = "Counts as Deny when time runs out"
    public static let seeInSession = "See it in the session"
    public static let wantsTo = "Wants to"
    public static let details = "Details"
    public static let asked = "Asked"
    public static let covers = "Covers"
    public static let oneUse = "One use"
    public static let request = "Request"
    public static let rawRequest = "Raw request"
    public static let show = "Show"
    public static let hide = "Hide"
    public static let yourAnswer = "Your answer"
    public static let typeAnswer = "Type your answer"
    public static let send = "Send"
    public static let approved = "Approved"
    public static let denied = "Denied"
    public static let answered = "Answered"
    public static let undo = "Undo"
    public static let changed = "This request changed before your decision was sent. Read it again before deciding."
    public static let filter = "Show"
}

/// One row of "Wants to": what kind of action, on what, and its conditions.
public struct OwnerInboxAction: Equatable, Sendable {
    public let verb: String
    public let target: String
    public let note: String?

    /// `{class, target, conditions?}` from Agent Relay; anything else keeps
    /// the words it carries, and as a last resort its JSON. Bidi controls
    /// are written out, so what is approved reads as it is.
    public init(_ action: JSONValue) {
        guard case .object(let fields) = action else {
            verb = ""
            target = OwnerInbox.visible(OwnerInbox.actionText(action))
            note = nil
            return
        }
        func text(_ key: String) -> String? {
            if case .string(let value)? = fields[key], !value.isEmpty { return value }
            return nil
        }
        let kind = text("class") ?? text("kind")
        verb = OwnerInbox.visible(kind.map(Self.verb) ?? "")
        target = OwnerInbox.visible(text("target") ?? text("command") ?? OwnerInbox.actionText(action))
        if case .object(let conditions)? = fields["conditions"], !conditions.isEmpty {
            note = OwnerInbox.visible(conditions.keys.sorted().map { key in
                if case .string(let value)? = conditions[key] { return "\(key): \(value)" }
                return key
            }.joined(separator: ", "))
        } else {
            note = nil
        }
    }

    /// `push` reads "Push", `secret_write` reads "Secret write".
    static func verb(_ kind: String) -> String {
        let words = kind.replacingOccurrences(of: "_", with: " ").replacingOccurrences(of: "-", with: " ")
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    /// "Push owner/repo:branch@sha".
    public var sentence: String { verb.isEmpty ? target : "\(verb) \(target)" }
}

/// What a decision was.
public enum OwnerInboxOutcomeWord: Equatable, Sendable {
    case approved, denied, answered

    public var label: String {
        switch self {
        case .approved: return OwnerInboxCardCopy.approved
        case .denied: return OwnerInboxCardCopy.denied
        case .answered: return OwnerInboxCardCopy.answered
        }
    }
}

/// Waiting shows the open requests, Done what was decided in this window.
public enum OwnerInboxTab: CaseIterable, Hashable, Sendable {
    case waiting, done

    public var label: String { self == .waiting ? OwnerInboxCardCopy.waiting : OwnerInboxCardCopy.done }
}

/// A decision held for the Undo window before it is sent.
public struct OwnerInboxHeld: Equatable, Sendable {
    /// The request as it was shown when decided.
    public let item: OwnerInboxItem
    public let outcome: OwnerInboxOutcomeWord
    /// The answer as shown: typed, or the picked choices' labels.
    public let answer: String?
    /// The picked choices, by id; empty for a typed answer.
    public var choiceIds: [String] = []
    /// Words typed beside the picked choices, on a multi-select question
    /// that allows another answer.
    public var other: String? = nil
    /// The words typed for this answer: the answer itself when no choice
    /// was picked, otherwise only what was typed beside the choices.
    public var typed: String? { choiceIds.isEmpty ? answer : other }
    /// Tells one hold from the next, so a stale timer sends nothing.
    public let token: Int
}

/// A decision sent from this window.
public struct OwnerInboxDone: Equatable, Sendable {
    public let item: OwnerInboxItem
    public let outcome: OwnerInboxOutcomeWord
    public let answer: String?
    public let at: Date
}

extension OwnerInbox {
    /// How long a decision waits before it is sent (Part B §1.7).
    public static let undoWindow: Duration = .seconds(5)

    public static func cardActions(_ item: OwnerInboxItem) -> [OwnerInboxAction] {
        item.actions.map(OwnerInboxAction.init)
    }

    /// A question's text, or the first action asked for, on one line.
    public static func title(_ item: OwnerInboxItem) -> String {
        let text = item.question ?? item.actions.first.map { OwnerInboxAction($0).sentence } ?? item.note ?? ""
        return text.split(separator: "\n", omittingEmptySubsequences: false).first.map(String.init) ?? ""
    }

    /// Blocking and urgent requests show the amber mark.
    public static func isUrgent(_ item: OwnerInboxItem) -> Bool {
        item.severity == .blocking || item.severity == .urgent
    }

    /// "now", "4m", "1h", "2d" since it was asked.
    public static func ago(_ item: OwnerInboxItem, now: Date = Date()) -> String {
        guard let date = date(item.createdAt) else { return "" }
        let seconds = max(0, Int(now.timeIntervalSince(date)))
        switch seconds {
        case ..<60: return "now"
        case ..<3600: return "\(seconds / 60)m"
        case ..<86400: return "\(seconds / 3600)h"
        default: return "\(seconds / 86400)d"
        }
    }

    /// Whole minutes until it expires, at least 1; nil without an expiry.
    public static func minutesLeft(_ item: OwnerInboxItem, now: Date = Date()) -> Int? {
        guard let at = item.expiresAt, let date = date(at) else { return nil }
        return max(1, Int((date.timeIntervalSince(now) / 60).rounded(.up)))
    }

    /// The expiry as "HH:mm" in local time.
    public static func expiresClock(_ item: OwnerInboxItem, timeZone: TimeZone = .current) -> String? {
        guard let at = item.expiresAt, let date = date(at) else { return nil }
        return clock(date, timeZone: timeZone)
    }

    public static func clock(_ date: Date, timeZone: TimeZone = .current) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: date)
    }

    /// The request as the core sent it, for Raw request, with bidi controls
    /// written out.
    public static func raw(_ item: OwnerInboxItem) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return (try? encoder.encode(item)).map { visible(String(decoding: $0, as: UTF8.self)) } ?? ""
    }

    /// Whether a held decision may still be sent: the request is still
    /// listed, unchanged in every field but notification delivery, and has
    /// not expired. Anything else is read again before deciding.
    public static func stillAsShown(_ shown: OwnerInboxItem, current: OwnerInboxItem?, now: Date = Date()) -> Bool {
        guard let current else { return false }
        guard let data = try? JSONEncoder().encode(current),
              var fields = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return false }
        fields["alerted"] = shown.alerted
        guard let normalized = try? JSONSerialization.data(withJSONObject: fields),
              let request = try? JSONDecoder().decode(OwnerInboxItem.self, from: normalized),
              request == shown else { return false }
        return !isExpired(shown, now: now)
    }

    /// Urgent first, then the order they arrived in; the requests of one
    /// agent stay together, after that agent's first.
    public static func ordered(_ items: [OwnerInboxItem]) -> [OwnerInboxItem] {
        let sorted = sorted(items)
        var groups: [String: [OwnerInboxItem]] = [:]
        var order: [String] = []
        for item in sorted {
            let key = item.requesterAgentId.flatMap { $0.isEmpty ? nil : "agent:\($0)" } ?? "item:\(item.requestId)"
            if groups[key] == nil { order.append(key) }
            groups[key, default: []].append(item)
        }
        return order.flatMap { groups[$0] ?? [] }
    }

    static func date(_ text: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
    }
}

/// The request card at the top of a session (spec Part B §2): the same
/// requests as the Inbox, matched to the session by the agent's relay name.
/// `gtk/src/models/owner_inbox.rs` (`OwnerInboxBanner`) on Linux and Windows.
public enum SessionRequestCopy {
    public static let waitingApproval = "Waiting for your approval"
    public static let waitingAnswer = "Waiting for your answer"
    public static let urgent = "Urgent"
    public static let details = "Details"
    public static let answerInInbox = "Answer in Inbox"
    public static let back = "Back to the approval in Inbox"
    public static func more(_ count: Int) -> String { "+\(count) more in Inbox" }
}

public struct SessionRequestBanner: Equatable, Sendable {
    /// The request the card shows: the one the session was opened from if it
    /// still waits, otherwise the session's first open request.
    public let item: OwnerInboxItem
    /// The session's other open requests.
    public let more: Int
    /// The session was opened from this request in the Inbox.
    public let fromInbox: Bool
}

extension OwnerInboxList {
    /// The session's open requests, in Inbox order, whatever the Inbox's own
    /// search and filter; a held or sending request is left out.
    public func waiting(from agent: String?) -> [OwnerInboxItem] {
        guard let name = agent?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !name.isEmpty else { return [] }
        return OwnerInbox.ordered(items).filter {
            $0.requestId != held?.item.requestId && $0.requestId != sending
                && $0.requesterName?.lowercased() == name && !OwnerInbox.isExpired($0)
        }
    }

    /// What the session's card shows, or nil when nothing waits on it.
    public func banner(for agent: String?, origin: String?) -> SessionRequestBanner? {
        let open = waiting(from: agent)
        let origin = origin.flatMap { id in open.first { $0.requestId == id } }
        guard let item = origin ?? open.first else { return nil }
        return SessionRequestBanner(item: item, more: open.count - 1, fromInbox: origin != nil)
    }

    /// The decision held for one of the session's requests, for the
    /// just-decided row with Undo.
    public func heldDecision(from agent: String?) -> OwnerInboxHeld? {
        guard let held, let name = agent?.lowercased(), held.item.requesterName?.lowercased() == name else { return nil }
        return held
    }
}
