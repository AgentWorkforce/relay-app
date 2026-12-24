import Foundation

/// Needs your input: the questions and approval requests the person's own
/// agents are waiting on, from the core's `owner_inbox.*`. Linux and
/// Windows have the same rules and words in `gtk/src/models/owner_inbox.rs`.
///
/// What an item says is shown in the window only: nothing here logs it.
public enum OwnerInboxCopy {
    public static let title = WorkspaceSidebarCopy.inbox
    public static let subtitle = "Questions and approval requests from your agents."
    public static let all = "All"
    public static let questions = "Questions"
    public static let approvals = "Approvals"
    public static let empty = "Nothing needs your input right now."
    public static let emptyFiltered = "Nothing of this kind needs your input."
    public static let loading = "Reading what needs your input…"
    public static let offline = "Agent Relay can't reach your inbox right now. What's shown may be out of date."
    public static let signInAgain = "Sign in to Agent Relay again to see what needs your input."
    public static let unavailable = "Your workspace doesn't have an inbox yet."
    public static let truncated = "There are more than these. Answer some to see the rest."
    public static let expired = "Request expired"
    public static let answerPlaceholder = "Your answer"
    public static let send = "Send answer"
    public static let approve = "Approve"
    public static let deny = "Deny"
    public static let openSession = "Open session"
    public static let sending = "Sending…"
    public static let blocking = "Blocking"
    public static let urgent = "Urgent"
    public static let question = "Question"
    public static let approval = "Approval"
    public static let unknownAgent = "An agent"
    public static let actions = "Wants to run"
    public static let singleUse = "Approval covers one use."
    public static let yes = "Yes"
    public static let no = "No"
    public static let submit = "Submit"
    public static let otherPlaceholder = "Or type another answer"
    /// The field beside tick boxes, where Send and Submit both send the
    /// ticks with the words.
    public static let tickOtherPlaceholder = "Add your own words. Any ticks are sent with them."
    public static let session = "session"
    /// Leads the source line: the agent says it, the site does not check it.
    public static let reported = "Agent reports:"
}

/// How a question is answered in the window. `gtk/src/models/owner_inbox.rs`'s
/// `OwnerInboxAnswerStyle` matches.
public enum OwnerInboxAnswerStyle: Equatable, Sendable {
    /// In words only, as before choices.
    case text
    /// An exact yes/no pair: big Yes and No buttons.
    case yesNo(yes: OwnerInboxChoice, no: OwnerInboxChoice)
    /// One button per choice, in order; a tap answers.
    case pick
    /// A tick box per choice and Submit.
    case tick
}

public enum OwnerInbox {
    /// The link a notification opens an item with: this and the item's id
    /// (desktop-core's `owner_inbox::LINK`).
    public static let link = "agent-relay-owner-inbox:"
    /// The conflict an expired item gets (desktop-core's `owner_inbox::EXPIRED`).
    public static let expiredMessage = "Request expired"
    /// The longest answer the core takes.
    public static let maxAnswer = 4000

    /// The item a notification's link opens; nil for any other link.
    public static func linkItem(_ link: String) -> String? {
        guard link.hasPrefix(Self.link) else { return nil }
        let id = String(link.dropFirst(Self.link.count))
        let prefix = id.prefix(4)
        let rest = id.dropFirst(4)
        guard prefix == "huq_" || prefix == "apq_", (8...64).contains(rest.count),
              rest.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else { return nil }
        return id
    }

    /// Most severe first, then oldest, then by id; the core sends them so.
    public static func sorted(_ items: [OwnerInboxItem]) -> [OwnerInboxItem] {
        items.sorted { a, b in
            if rank(a.severity) != rank(b.severity) { return rank(a.severity) < rank(b.severity) }
            if a.createdAt != b.createdAt { return a.createdAt < b.createdAt }
            return a.requestId < b.requestId
        }
    }

    private static func rank(_ severity: OwnerInboxSeverity) -> Int {
        switch severity {
        case .blocking: return 0
        case .urgent: return 1
        case .normal: return 2
        case .unknown: return 3
        }
    }

    /// What a failed answer or decision means.
    public static func outcome(_ error: Error) -> OwnerInboxOutcome {
        guard let error = error as? CoreError else { return .failed(error.localizedDescription) }
        switch error.kind {
        case "conflict" where error.message == expiredMessage: return .expired
        case "conflict", "not_found": return .leave
        default: return .failed(error.message)
        }
    }

    /// Whether the item's own expiry has passed; nil never expires.
    public static func isExpired(_ item: OwnerInboxItem, now: Date = Date()) -> Bool {
        guard let at = item.expiresAt, let date = rfc3339(at) else { return false }
        return date <= now
    }

    public static func requestedAt(_ item: OwnerInboxItem, timeZone: TimeZone = .current) -> String? {
        guard let date = rfc3339(item.createdAt) else { return nil }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = "MMM d yyyy, HH:mm"
        return formatter.string(from: date)
    }

    private static func rfc3339(_ text: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
    }

    /// An approval request's action, as words.
    public static func actionText(_ action: JSONValue) -> String {
        if case .string(let text) = action { return text }
        if case .object(let fields) = action {
            for key in ["summary", "description", "label", "command"] {
                if case .string(let text)? = fields[key] { return text }
            }
        }
        guard let data = try? JSONEncoder().encode(action) else { return "" }
        return String(decoding: data, as: UTF8.self)
    }

    /// Who asked, as shown: bidi controls are written out. Matching a
    /// session uses `requesterName` itself.
    public static func requester(_ item: OwnerInboxItem) -> String {
        visible(item.requesterName ?? OwnerInboxCopy.unknownAgent)
    }

    /// `text` with its bidi format controls written out (`\u{202E}`), so
    /// they cannot reorder what a person reads before deciding.
    /// desktop-core's `owner_inbox::client::visible` matches.
    public static func visible(_ text: String) -> String {
        var shown = String.UnicodeScalarView()
        for scalar in text.unicodeScalars {
            switch scalar.value {
            case 0x061C, 0x200E, 0x200F, 0x202A...0x202E, 0x2066...0x2069:
                shown.append(contentsOf: String(format: "\\u{%04X}", scalar.value).unicodeScalars)
            default: shown.append(scalar)
            }
        }
        return String(shown)
    }

    /// Whether an answer can be sent: 1 to 4000 characters, not only spaces.
    public static func answerOK(_ answer: String) -> Bool {
        !answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && answer.count <= maxAnswer
    }

    /// The choice-id pairs that read as yes and no. Only ids decide: a
    /// label is the agent's free text.
    static let yesNoIds: [(String, String)] = [("yes", "no"), ("approve", "deny"), ("allow", "deny")]

    /// How `item` is answered: its choices decide, and a question without
    /// any is answered in words. `allowOther` adds the text field to any.
    public static func answerStyle(_ item: OwnerInboxItem) -> OwnerInboxAnswerStyle {
        guard item.kind == .question, !item.choices.isEmpty else { return .text }
        if item.multiSelect { return .tick }
        if item.choices.count == 2 {
            let first = item.choices[0], second = item.choices[1]
            let a = first.id.lowercased(), b = second.id.lowercased()
            for (yes, no) in yesNoIds {
                if a == yes && b == no { return .yesNo(yes: first, no: second) }
                if a == no && b == yes { return .yesNo(yes: second, no: first) }
            }
        }
        return .pick
    }

    /// Whether `item` has an answer field: a question without choices, or
    /// one whose choices allow another answer. Return starts it.
    public static func takesWords(_ item: OwnerInboxItem) -> Bool {
        item.kind == .question && (answerStyle(item) == .text || item.allowOther)
    }

    /// Whether what is typed can go beside `item`'s ticks: it takes no
    /// words, nothing is typed, or the words are an answer the core takes.
    /// Otherwise Submit waits, so words are never left out unsaid.
    public static func wordsBesideOK(_ item: OwnerInboxItem, _ typed: String) -> Bool {
        let words = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        return !(item.multiSelect && item.allowOther) || words.isEmpty || answerOK(words)
    }

    /// What shows under a choice titled `title`: the agent's own label
    /// when the title is Yes or No and says otherwise, then its
    /// description. nil when there is neither.
    public static func choiceNote(_ choice: OwnerInboxChoice, title: String) -> String? {
        var parts: [String] = []
        let label = choice.label.trimmingCharacters(in: .whitespacesAndNewlines)
        if !label.isEmpty, label.lowercased() != title.lowercased() { parts.append(label) }
        if let description = choice.description?.trimmingCharacters(in: .whitespacesAndNewlines), !description.isEmpty {
            parts.append(description)
        }
        return parts.isEmpty ? nil : parts.joined(separator: " — ")
    }

    /// Where the agent says the question was asked: "Agent reports: Codex ·
    /// session 019b2f4e… · Bash · relay-app". nil when the site said nothing.
    public static func sourceLine(_ item: OwnerInboxItem) -> String? {
        guard let source = item.source else { return nil }
        var parts: [String] = []
        if let harness = source.harness { parts.append(harnessName(harness)) }
        if let session = source.sessionId {
            parts.append("\(OwnerInboxCopy.session) \(session.prefix(8))\(session.count > 8 ? "…" : "")")
        }
        if let tool = source.tool { parts.append(tool) }
        if let cwd = source.cwdLabel { parts.append(cwd) }
        return parts.isEmpty ? nil : "\(OwnerInboxCopy.reported) " + parts.joined(separator: " · ")
    }

    /// A harness as people name it; one this build does not know, as sent.
    public static func harnessName(_ harness: String) -> String {
        let key = harness.lowercased().replacingOccurrences(of: "-", with: "_").replacingOccurrences(of: " ", with: "_")
        switch key {
        case "codex": return "Codex"
        case "claude", "claude_code": return "Claude Code"
        case "cursor": return "Cursor"
        case "copilot": return "Copilot"
        case "devin": return "Devin"
        case "gemini": return "Gemini"
        case "grok": return "Grok"
        case "opencode", "open_code": return "OpenCode"
        case "antigravity": return "Antigravity"
        default: return harness
        }
    }

    /// "Question", "Approval", led by how pressing it is.
    public static func kindWords(_ item: OwnerInboxItem) -> String {
        let kind = item.kind == .approval ? OwnerInboxCopy.approval : OwnerInboxCopy.question
        switch item.severity {
        case .blocking: return "\(OwnerInboxCopy.blocking) · \(kind)"
        case .urgent: return "\(OwnerInboxCopy.urgent) · \(kind)"
        default: return kind
        }
    }

    /// A row's one line: the question, or the first action asked for.
    public static func summary(_ item: OwnerInboxItem) -> String {
        let first = item.question ?? item.actions.first.map(actionText) ?? item.note ?? ""
        return first.split(separator: "\n", omittingEmptySubsequences: false).first.map(String.init) ?? ""
    }
}

/// Which items the list shows.
public enum OwnerInboxFilter: CaseIterable, Hashable, Sendable {
    case all, questions, approvals

    public var label: String {
        switch self {
        case .all: return OwnerInboxCopy.all
        case .questions: return OwnerInboxCopy.questions
        case .approvals: return OwnerInboxCopy.approvals
        }
    }

    public func shows(_ kind: OwnerInboxKind) -> Bool {
        switch self {
        case .all: return true
        case .questions: return kind == .question
        case .approvals: return kind == .approval
        }
    }
}

/// What a failed answer or decision means for the item.
public enum OwnerInboxOutcome: Equatable, Sendable {
    /// Answered or decided elsewhere, or gone: it leaves the list.
    case leave
    /// It expired: "Request expired", and the list is read again.
    case expired
    /// It stays; the sentence says why.
    case failed(String)
}

/// What the window knows of the inbox, for the account shown now.
public struct OwnerInboxList: Equatable, Sendable {
    public private(set) var items: [OwnerInboxItem] = []
    public private(set) var count = 0
    /// The core's `status`; empty until read.
    public private(set) var status = ""
    public private(set) var truncated = false
    private var revision: Int?
    public var filter: OwnerInboxFilter = .all
    /// The item opened in place.
    /// Choosing another clears the ticked choices.
    public var open: String? {
        didSet { if open != oldValue { picked = [] } }
    }
    /// An item to open with the next listing (a notification's).
    public var wanted: String?
    /// The item an answer or decision is being sent for.
    public var sending: String?
    /// "Request expired", or why the last action failed.
    public var notice: String?
    /// The choices ticked on the open multi-select question, by id.
    public private(set) var picked: [String] = []

    public init() {}

    /// Ticks or unticks one of the open question's choices.
    public mutating func toggleChoice(_ id: String) {
        if let at = picked.firstIndex(of: id) { picked.remove(at: at) } else { picked.append(id) }
    }

    /// Takes the core's state; true when what the window shows changed.
    /// Signed out, it holds nothing and counts nothing.
    @discardableResult
    public mutating func apply(_ state: OwnerInboxState) -> Bool {
        if !state.signedIn || state.status == "signed_out" {
            let changed = !items.isEmpty || count != 0 || status != state.status
            self = OwnerInboxList()
            status = state.status
            return changed
        }
        // Revisions belong to one core process and may restart at zero.
        // The controller rejects reads that predate a settled action.
        let sorted = OwnerInbox.sorted(state.items)
        let changed = revision != state.revision || status != state.status
            || items != sorted || count != state.count || truncated != state.truncated
        revision = state.revision
        status = state.status
        truncated = state.truncated
        count = state.count
        items = sorted
        // A notification's item opens with the first listing after its
        // click; one no longer listed was settled elsewhere.
        if let wanted { self.wanted = nil; openItem(wanted) }
        if let open, item(open) == nil { self.open = nil; picked = [] }
        return changed
    }

    /// Search requests: the agent's name or the title, any case.
    public var search = ""
    /// Waiting or Done.
    public var tab: OwnerInboxTab = .waiting
    /// A decision waiting out the Undo window; its request leaves Waiting.
    public private(set) var held: OwnerInboxHeld?
    /// What this window decided, newest first.
    public private(set) var done: [OwnerInboxDone] = []
    private var holds = 0

    /// Waiting: urgent first, then oldest, each agent's requests together;
    /// the kind filter and search apply, and a held or sending request is
    /// left out.
    public var shown: [OwnerInboxItem] {
        OwnerInbox.ordered(items).filter {
            filter.shows($0.kind) && $0.requestId != held?.item.requestId && $0.requestId != sending && matches($0)
        }
    }

    /// Done, newest first, with the same filter and search.
    public var decided: [OwnerInboxDone] {
        done.filter { filter.shows($0.item.kind) && matches($0.item) }
    }

    /// How many each tab holds, for the filter menu.
    public func count(_ tab: OwnerInboxTab, _ kind: OwnerInboxFilter? = nil) -> Int {
        let kind = kind ?? filter
        switch tab {
        case .waiting:
            return OwnerInbox.ordered(items).filter {
                kind.shows($0.kind) && $0.requestId != held?.item.requestId && $0.requestId != sending && matches($0)
            }.count
        case .done: return done.filter { kind.shows($0.item.kind) && matches($0.item) }.count
        }
    }

    private func matches(_ item: OwnerInboxItem) -> Bool {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return true }
        return OwnerInbox.requester(item).localizedCaseInsensitiveContains(query)
            || OwnerInbox.title(item).localizedCaseInsensitiveContains(query)
    }

    /// The request the detail shows: the one opened, or the first listed.
    public var selected: String? {
        switch tab {
        case .waiting:
            let rows = shown
            if let open, rows.contains(where: { $0.requestId == open }) { return open }
            return rows.first?.requestId
        case .done:
            let rows = decided
            if let open, rows.contains(where: { $0.item.requestId == open }) { return open }
            return rows.first?.item.requestId
        }
    }

    /// Moves the selection one row down or up the list shown.
    public mutating func step(_ offset: Int) {
        let ids = tab == .waiting ? shown.map(\.requestId) : decided.map(\.item.requestId)
        guard !ids.isEmpty else { return }
        let index = selected.flatMap { ids.firstIndex(of: $0) } ?? 0
        open = ids[min(max(index + offset, 0), ids.count - 1)]
    }

    /// Holds a decision for the Undo window and selects the next request,
    /// or the previous one after the last. Nil while another is held (the
    /// model sends that one first), while this one is sending, or when the
    /// request is not listed.
    public mutating func hold(_ requestId: String, _ outcome: OwnerInboxOutcomeWord, answer: String? = nil,
                              choiceIds: [String] = [], other: String? = nil) -> OwnerInboxHeld? {
        guard held == nil, sending != requestId, let item = item(requestId) else { return nil }
        let ids = shown.map(\.requestId)
        let index = ids.firstIndex(of: requestId)
        holds += 1
        let staged = OwnerInboxHeld(item: item, outcome: outcome, answer: answer, choiceIds: choiceIds, other: other,
                                    token: holds)
        held = staged
        notice = nil
        if let index {
            let rest = ids.filter { $0 != requestId }
            open = rest.isEmpty ? nil : rest[min(index, rest.count - 1)]
        }
        return staged
    }

    /// Takes back the held decision; its request is listed and selected
    /// again. The id, or nil when nothing was held.
    @discardableResult
    public mutating func undo() -> String? {
        guard let held else { return nil }
        self.held = nil
        tab = .waiting
        open = held.item.requestId
        return held.item.requestId
    }

    /// The held decision leaves the hold to be sent.
    public mutating func release(_ token: Int) -> OwnerInboxHeld? {
        guard let held, held.token == token else { return nil }
        self.held = nil
        return held
    }

    /// A sent decision goes to Done.
    public mutating func record(_ held: OwnerInboxHeld, at: Date = Date()) {
        settle(held.item.requestId)
        done.insert(OwnerInboxDone(item: held.item, outcome: held.outcome, answer: held.answer, at: at), at: 0)
    }

    public func item(_ requestId: String) -> OwnerInboxItem? { items.first { $0.requestId == requestId } }

    /// Opens a listed item in place, showing every kind when the filter
    /// would hide it; false when it is not listed.
    @discardableResult
    public mutating func openItem(_ requestId: String) -> Bool {
        guard let kind = item(requestId)?.kind else { return false }
        if !filter.shows(kind) { filter = .all }
        tab = .waiting
        open = requestId
        notice = nil
        return true
    }

    /// An answered or decided item leaves the list at once.
    public mutating func settle(_ requestId: String) {
        let before = items.count
        items.removeAll { $0.requestId == requestId }
        if items.count < before { count = max(0, count - 1) }
        if open == requestId { open = nil; picked = [] }
        if sending == requestId { sending = nil }
    }

    /// Takes a failed answer or decision.
    @discardableResult
    public mutating func failed(_ requestId: String, _ error: Error) -> OwnerInboxOutcome {
        let outcome = OwnerInbox.outcome(error)
        if sending == requestId { sending = nil }
        switch outcome {
        case .leave: settle(requestId)
        case .expired:
            settle(requestId)
            notice = OwnerInboxCopy.expired
        case .failed(let message): notice = message
        }
        return outcome
    }

    /// The sentence that stands for the list when the core says why it has
    /// none, or that it may be stale.
    public var statusNote: String? {
        switch status {
        case "", "loading": return OwnerInboxCopy.loading
        case "offline": return OwnerInboxCopy.offline
        case "sign_in_again": return OwnerInboxCopy.signInAgain
        case "unavailable": return OwnerInboxCopy.unavailable
        default: return nil
        }
    }
}
