import Foundation
import Combine
import CryptoKit

/// Decoded only from the configured owner's inbox API, never from chat messages.
struct OwnerApprovalRequest: Decodable, Equatable, Identifiable {
    struct Requester: Decodable, Equatable { let agent_id: String; let name: String }
    struct Action: Decodable, Equatable {
        let `class`: String
        let target: String
        let conditions: [OwnerApprovalJSON]?
    }
    let kind: String
    let request_id: String
    let status: String
    let severity: String
    let requester: Requester
    let created_at: Date
    let expires_at: Date?
    let action_digest: String
    let approve_url: String
    let actions: [Action]?
    let note: String?
    /// Display-only metadata from the owner's detail route.
    let environment: String?
    let approval_id: String?
    let answer: String?
    let other: String?
    let cancelled_at: Date?
    let single_use: Bool?
    let replacement_required: Bool?
    let question: String?
    struct Choice: Equatable, Identifiable {
        let id: String
        let label: String
        var description: String? = nil
    }
    /// Where the question was asked, as the agent's harness reported it. Display only.
    struct Source: Equatable {
        let harness: String?
        let session_id: String?
        let tool: String?
        let cwd_label: String?
    }
    let choices: OwnerApprovalJSON?
    let choice_id: String?
    /// The settled choices of an answered question; older servers send only `choice_id`.
    let choice_ids: [String]?
    /// Several choices may be picked. Only meaningful with readable choices.
    let multi_select: Bool
    /// An answer in words may be sent instead of a choice.
    let allow_other: Bool
    let source: Source?
    /// Preserve wire order; malformed shapes stay read-only. A description and
    /// keys added later are allowed, so a newer server never hides the buttons.
    var structuredChoices: [Choice]? {
        guard case .array(let values) = choices, (2...10).contains(values.count) else { return nil }
        var result: [Choice] = []
        for value in values {
            guard case .object(let fields) = value,
                  case .string(let id) = fields["id"], case .string(let label) = fields["label"],
                  Self.matches(id, "^[A-Za-z0-9_-]{1,64}$"), !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  label.utf16.count <= 200, !label.contains("\0"), !result.contains(where: { $0.id == id }) else { return nil }
            var description: String?
            switch fields["description"] {
            case nil, .null?: description = nil
            case .string(let text)?:
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                guard text.utf16.count <= 1000, !text.contains("\0") else { return nil }
                description = trimmed.isEmpty ? nil : text
            default: return nil
            }
            result.append(Choice(id: id, label: label, description: description))
        }
        return result
    }
    /// The settled choices, however the server reported them.
    var answeredChoiceIDs: [String]? { choice_ids ?? choice_id.map { [$0] } }
    let decided_at: Date?
    let answered_at: Date?
    /// The session that asked, as the server recorded it. Older servers and requests send none.
    let origin_session_id: String?
    let origin_session_kind: String?
    let origin_thread_id: String?
    let origin_run_id: String?
    var id: String { request_id }

    // Legacy staging cards remain readable, but missing digests never permit a decision.
    private enum CodingKeys: String, CodingKey {
        case kind, request_id, status, severity, requester, created_at, expires_at, action_digest, approve_url
        case actions, note, single_use, replacement_required, question, choices, choice_id, decided_at, answered_at
        case choice_ids, multi_select, allow_other, source
        case environment, approval_id, answer, other, cancelled_at
        case origin_session_id, origin_session_kind, origin_thread_id, origin_run_id
    }
    init(from decoder: Decoder) throws {
        let box = try decoder.container(keyedBy: CodingKeys.self)
        request_id = try box.decode(String.self, forKey: .request_id)
        kind = try box.decodeIfPresent(String.self, forKey: .kind) ?? (request_id.hasPrefix("apq_") ? "approval" : "unsupported")
        status = try box.decode(String.self, forKey: .status)
        severity = try box.decodeIfPresent(String.self, forKey: .severity) ?? "normal"
        requester = try box.decode(Requester.self, forKey: .requester)
        created_at = try box.decode(Date.self, forKey: .created_at)
        expires_at = try box.decodeIfPresent(Date.self, forKey: .expires_at)
        action_digest = try box.decodeIfPresent(String.self, forKey: .action_digest) ?? ""
        approve_url = try box.decodeIfPresent(String.self, forKey: .approve_url) ?? ""
        actions = try box.decodeIfPresent([Action].self, forKey: .actions)
        note = try box.decodeIfPresent(String.self, forKey: .note)
        environment = try? box.decodeIfPresent(String.self, forKey: .environment)
        approval_id = try? box.decodeIfPresent(String.self, forKey: .approval_id)
        answer = try? box.decodeIfPresent(String.self, forKey: .answer)
        other = try? box.decodeIfPresent(String.self, forKey: .other)
        cancelled_at = try? box.decodeIfPresent(Date.self, forKey: .cancelled_at)
        single_use = try box.decodeIfPresent(Bool.self, forKey: .single_use)
        replacement_required = try box.decodeIfPresent(Bool.self, forKey: .replacement_required)
        question = try box.decodeIfPresent(String.self, forKey: .question)
        choices = try box.decodeIfPresent(OwnerApprovalJSON.self, forKey: .choices)
        choice_id = try box.decodeIfPresent(String.self, forKey: .choice_id)
        // Additions after #7029: a surprise in any of them must not hide a request.
        choice_ids = try? box.decodeIfPresent([String].self, forKey: .choice_ids)
        multi_select = (try? box.decodeIfPresent(Bool.self, forKey: .multi_select)) == true
        allow_other = (try? box.decodeIfPresent(Bool.self, forKey: .allow_other)) == true
        if case .object(let fields)? = try? box.decodeIfPresent(OwnerApprovalJSON.self, forKey: .source) {
            func part(_ key: String) -> String? {
                guard case .string(let text)? = fields[key] else { return nil }
                let line = text.components(separatedBy: .whitespacesAndNewlines).filter { !$0.isEmpty }.joined(separator: " ")
                return line.isEmpty ? nil : String(line.prefix(120))
            }
            let found = Source(harness: part("harness"), session_id: part("session_id"), tool: part("tool"), cwd_label: part("cwd_label"))
            source = found == Source(harness: nil, session_id: nil, tool: nil, cwd_label: nil) ? nil : found
        } else {
            source = nil
        }
        decided_at = try box.decodeIfPresent(Date.self, forKey: .decided_at)
        answered_at = try box.decodeIfPresent(Date.self, forKey: .answered_at)
        // Only a link back to the session: a surprise here must not hide a request.
        func origin(_ key: CodingKeys) -> String? {
            guard let value = try? box.decodeIfPresent(String.self, forKey: key), !value.isEmpty else { return nil }
            return value
        }
        origin_session_id = origin(.origin_session_id)
        origin_session_kind = origin(.origin_session_kind)
        origin_thread_id = origin(.origin_thread_id)
        origin_run_id = origin(.origin_run_id)
    }

    var title: String {
        if let question { return OwnerApprovalText.prose(question) }
        return actions?.map { OwnerApprovalText.visible(Self.actionName($0.class) + " · " + $0.target) }.joined(separator: "\n") ?? "Approval request"
    }
    /// "pr_ops" reads as "PR ops", "secret_change" as "Secret change".
    static func actionName(_ name: String) -> String {
        let words = name.replacingOccurrences(of: "_", with: " ")
        return words.hasPrefix("pr ") ? "PR" + words.dropFirst(2) : words.prefix(1).uppercased() + words.dropFirst()
    }
    var settledAt: Date? { decided_at ?? answered_at }

    func permits(_ decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]? = nil, now: Date) -> Bool {
        guard status == "pending", expires_at.map({ $0 > now }) ?? true,
              Self.matches(action_digest, "^[a-f0-9]{64}$") else { return false }
        switch (kind, decision) {
        case ("approval", .approve), ("approval", .deny):
            guard choiceIDs == nil, Self.matches(id, "^apq_[A-Za-z0-9]{8,64}$"), let actions, !actions.isEmpty,
                  actions.allSatisfy({ !$0.class.isEmpty && !$0.target.isEmpty }) else { return false }
            return decision == .deny || (single_use == true && replacement_required != true)
        case ("question", .answer):
            guard Self.matches(id, "^huq_[A-Za-z0-9]{8,64}$"), question?.isEmpty == false else { return false }
            func wordsOK(_ answer: String?) -> Bool {
                guard let answer, !answer.isEmpty, answer.utf16.count <= 4000, !answer.contains("\0") else { return false }
                return true
            }
            guard choices != nil && choices != .null else { return choiceIDs == nil && wordsOK(answer) }
            // Choices the app can't read can't be answered at all.
            guard let options = structuredChoices else { return false }
            // The picked choices, or (when allowed) words; both only on a
            // multi-select question that allows words, as Control's resolveSelection.
            guard let picked = choiceIDs else { return allow_other && wordsOK(answer) }
            guard !picked.isEmpty, Set(picked).count == picked.count,
                  picked.count == 1 || multi_select else { return false }
            if answer != nil { guard multi_select, allow_other, wordsOK(answer) else { return false } }
            return picked.allSatisfy { id in options.contains { $0.id == id } }
        default: return false
        }
    }
    static func matches(_ value: String, _ pattern: String) -> Bool {
        value.range(of: pattern, options: .regularExpression) != nil
    }
}

enum OwnerApprovalDecision: String, Codable { case approve, deny, answer }

/// Keep every condition field, including execution pins, when rendering the card.
indirect enum OwnerApprovalJSON: Codable, Equatable {
    case object([String: OwnerApprovalJSON]), array([OwnerApprovalJSON]), string(String), number(Double), bool(Bool), null
    init(from decoder: Decoder) throws {
        let box = try decoder.singleValueContainer()
        if box.decodeNil() { self = .null }
        else if let value = try? box.decode(Bool.self) { self = .bool(value) }
        else if let value = try? box.decode(String.self) { self = .string(value) }
        else if let value = try? box.decode(Double.self) { self = .number(value) }
        else if let value = try? box.decode([String: Self].self) { self = .object(value) }
        else { self = .array(try box.decode([Self].self)) }
    }
    func encode(to encoder: Encoder) throws {
        var box = encoder.singleValueContainer()
        switch self {
        case .object(let value): try box.encode(value)
        case .array(let value): try box.encode(value)
        case .string(let value): try box.encode(value)
        case .number(let value): try box.encode(value)
        case .bool(let value): try box.encode(value)
        case .null: try box.encodeNil()
        }
    }
    var display: String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return (try? String(decoding: encoder.encode(self), as: UTF8.self)) ?? "Unavailable condition"
    }
}

struct OwnerApprovalEnvelope: Decodable {
    struct Capabilities: Decodable {
        struct Confirmation: Decodable { let version: Int; let human_client_only: Bool; let max_age_seconds: Int }
        let owner_confirmation_v1: Confirmation?
    }
    let items: [OwnerApprovalRequest]
    let truncated: Bool
    let capabilities: Capabilities?
    var supportsConfirmation: Bool {
        guard let value = capabilities?.owner_confirmation_v1 else { return false }
        return value.version == 1 && value.human_client_only && (1...300).contains(value.max_age_seconds)
    }
}

/// Memory-only capability. Never log, persist, link, notify, or relay this object.
struct OwnerApprovalConfirmation: Decodable {
    let confirmation_id: String
    let confirmation_token: String
    let expires_at: Date
    let decision: OwnerApprovalDecision
    let action_digest: String
    let request: OwnerApprovalRequest
    let choice_id: String?
    let choice_ids: [String]?
    /// The words a structured answer settles, alone or beside its choices.
    let other: String?

    init(confirmation_id: String, confirmation_token: String, expires_at: Date, decision: OwnerApprovalDecision,
         action_digest: String, request: OwnerApprovalRequest, choice_id: String? = nil, choice_ids: [String]? = nil,
         other: String? = nil) {
        self.confirmation_id = confirmation_id
        self.confirmation_token = confirmation_token
        self.expires_at = expires_at
        self.decision = decision
        self.action_digest = action_digest
        self.request = request
        self.choice_id = choice_id
        self.choice_ids = choice_ids
        self.other = other
    }

    /// How far this device's clock may run behind the server's.
    static let clockAllowance: TimeInterval = 300

    /// The choices this card settles: `choice_ids`, or the single `choice_id` of a #7029 server.
    var cardChoiceIDs: [String]? { choice_ids ?? choice_id.map { [$0] } }
    /// Control sends `choice_id` as the first of `choice_ids` (#466 compatibility); a card
    /// whose two disagree settles nothing.
    var cardChoicesAgree: Bool {
        guard let choice_id, let choice_ids else { return true }
        return choice_ids.first == choice_id
    }

    func validates(for original: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]? = nil, now: Date) -> Bool {
        let ordered = OwnerApprovalWire.ordered(choiceIDs, in: original)
        // A structured answer's card names its choices (none for words alone)
        // and the words it settles; a free-text card names neither.
        let structured = decision == .answer && original.structuredChoices != nil
        let typed = structured ? answer : nil
        let expectedIDs = structured ? ordered ?? [] : ordered
        return request.id == original.id && request.action_digest == original.action_digest &&
        cardChoicesAgree && cardChoiceIDs == expectedIDs && other == typed &&
        action_digest == OwnerApprovalWire.confirmationDigest(itemDigest: original.action_digest, choiceIDs: ordered,
                                                              other: typed, structured: structured) &&
        request.actions == original.actions && request.question == original.question && request.choices == original.choices &&
        request.multi_select == original.multi_select && request.allow_other == original.allow_other &&
        self.decision == decision && request.permits(decision, answer: answer, choiceIDs: choiceIDs, now: now) &&
        OwnerApprovalRequest.matches(confirmation_id, "^icf_[a-f0-9]{32}$") &&
        OwnerApprovalRequest.matches(confirmation_token, "^[a-f0-9]{64}$") && expires_at > now &&
        // Control issues full 300-second cards by its own clock. A phone a moment behind it
        // refused every one of them, so allow for the difference; Control enforces the deadline.
        expires_at <= now.addingTimeInterval(300 + Self.clockAllowance) && (request.expires_at.map { expires_at <= $0 } ?? true)
    }
}

enum OwnerApprovalCodec {
    static func decode<T: Decodable>(_ type: T.Type, from object: [String: Any]) throws -> T {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { decoder in
            let value = try decoder.singleValueContainer().decode(String.self)
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            guard let date = formatter.date(from: value) ?? ISO8601DateFormatter().date(from: value) else {
                throw OwnerApprovalFailure.invalidResponse
            }
            return date
        }
        return try decoder.decode(type, from: JSONSerialization.data(withJSONObject: object))
    }
}

enum OwnerApprovalWire {
    /// Picked choices in the agent's order, as the server binds them.
    static func ordered(_ picked: [String]?, in item: OwnerApprovalRequest) -> [String]? {
        guard let picked else { return nil }
        guard let options = item.structuredChoices else { return picked }
        return options.map(\.id).filter(picked.contains)
    }
    /// Control's `selectionDigest`: a free-text answer, and a structured
    /// one with nothing picked, confirm the item digest; one choice alone
    /// keeps the #466/#7029 `owner-inbox-v1-choice` vector; words alone bind
    /// `owner-inbox-v1-other`; anything else binds the ordered ids and the
    /// words or null as `owner-inbox-v1-choices`.
    static func confirmationDigest(itemDigest: String, choiceIDs: [String]?, other: String? = nil,
                                   structured: Bool = true) -> String {
        let ids = choiceIDs ?? []
        guard structured, !ids.isEmpty || other != nil else { return itemDigest }
        // The backend hashes JSON.stringify's compact UTF-8 array, which
        // leaves "/" unescaped.
        struct Selection: Encodable {
            let tag: String, item: String, ids: [String]?, id: String?, other: String?, bindsOther: Bool
            func encode(to encoder: Encoder) throws {
                var array = encoder.unkeyedContainer()
                try array.encode(tag)
                try array.encode(item)
                if let id { try array.encode(id) }
                if let ids { try array.encode(ids) }
                if bindsOther { if let other { try array.encode(other) } else { try array.encodeNil() } }
            }
        }
        let selection: Selection
        if ids.isEmpty {
            selection = Selection(tag: "owner-inbox-v1-other", item: itemDigest, ids: nil, id: nil, other: other, bindsOther: true)
        } else if ids.count == 1 && other == nil {
            selection = Selection(tag: "owner-inbox-v1-choice", item: itemDigest, ids: nil, id: ids[0], other: nil, bindsOther: false)
        } else {
            selection = Selection(tag: "owner-inbox-v1-choices", item: itemDigest, ids: ids, id: nil, other: other, bindsOther: true)
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        let data = try! encoder.encode(selection)
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
    /// One choice alone sends `choice_id`, which every choice-aware server reads; several,
    /// or choices with words, send `choice_ids`. Never both keys. Words go alone, or beside
    /// the choices only where `permits` allows it (multi-select that allows words).
    static func prepare(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]? = nil) -> [String: Any] {
        var body: [String: Any] = ["decision": decision.rawValue, "action_digest": item.action_digest]
        if decision == .answer {
            let picked = ordered(choiceIDs, in: item) ?? []
            if picked.count == 1 && answer == nil { body["choice_id"] = picked[0] }
            else if !picked.isEmpty { body["choice_ids"] = picked }
            if let answer { body["answer"] = answer }
        }
        return body
    }
    static func confirm(_ card: OwnerApprovalConfirmation) -> [String: Any] {
        ["confirmation_token": card.confirmation_token, "action_digest": card.action_digest]
    }
}

enum OwnerApprovalFailure: Error, LocalizedError {
    case http(Int), invalidResponse, unavailable, refusedByPolicy
    var errorDescription: String? {
        switch self {
        case .http(401), .http(403): return "Sign in again with your own account to review approvals."
        case .http(429): return "Too many requests. Wait a minute, then refresh."
        case .http(409): return "This card changed or expired. Refresh and review it again."
        case .http(404): return "This request or confirmation is no longer available."
        case .invalidResponse: return "The server returned an unsupported approval card. Refresh to try again."
        case .refusedByPolicy: return "Your workspace's delegation settings don't allow approving this request."
        case .unavailable: return "Owner confirmations are not available on this server yet."
        default: return "Could not reach your approval inbox. Refresh to try again."
        }
    }
    var requiresSignIn: Bool { if case .http(let status) = self { return status == 401 || status == 403 }; return false }
}

@MainActor protocol OwnerApprovalServing {
    var approvalScope: String { get }
    /// The person, workspace and sign-in behind `approvalScope`. Renewing the credential
    /// changes the scope and voids prepared cards, but it is still the same owner.
    var approvalOwner: String { get }
    var approvalScopeUpdates: AnyPublisher<String, Never> { get }
    func loadApprovalInbox() async throws -> OwnerApprovalEnvelope
    func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest
    func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceIDs: [String]?) async throws -> OwnerApprovalConfirmation
    func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest
}

extension OwnerApprovalServing {
    var approvalOwner: String { approvalScope }
    var approvalScopeUpdates: AnyPublisher<String, Never> { Empty().eraseToAnyPublisher() }
}

@MainActor final class OwnerApprovalInbox: ObservableObject {
    struct Review: Identifiable {
        let card: OwnerApprovalConfirmation
        let answer: String?
        let choiceIDs: [String]?
        var answerLabel: String? { OwnerApprovalText.answerLabel(answer, choiceIDs: choiceIDs, of: card.request) }
        /// The answer to confirm, a line per choice with what it means, then the typed words.
        var answerLines: [String] { OwnerApprovalText.answerLines(answer, choiceIDs: choiceIDs, of: card.request) }
        var id: String { card.confirmation_id }
    }
    @Published private(set) var items: [OwnerApprovalRequest] = []
    @Published private(set) var busy = false
    @Published private(set) var truncated = false
    @Published private(set) var needsRefresh = true
    @Published private(set) var notice: String?
    @Published private(set) var done: [OwnerApprovalRequest] = []
    @Published private(set) var updatedAt: Date?
    @Published private(set) var supportsDecisions = false
    @Published var review: Review?
    /// Decided on the card but not sent yet. Its row has left the list and Undo takes it back.
    struct Held: Identifiable, Equatable {
        let id = UUID()
        let item: OwnerApprovalRequest
        let decision: OwnerApprovalDecision
        let answer: String?
        let choiceIDs: [String]?
    }
    @Published private(set) var held: Held?
    /// Rows whose decision is held or on its way. A failed one returns to the list.
    @Published private(set) var leaving: Set<String> = []
    var waiting: [OwnerApprovalRequest] { items.filter { !leaving.contains($0.id) && $0.id != review?.card.request.id } }
    /// The next card can always be decided. A decision still in its window is sent at once.
    var canDecide: Bool { !needsRefresh && supportsDecisions && (review == nil || held != nil) }
    var undoWindow: Duration
    private var running: Held?
    private var tail: Task<Void, Never>?
    private var countdown: Task<Void, Never>?
    private var unsent = false
    private static let changedNotice = "This request changed. Review it and decide again."
    private static let unsentNotice = "Your last decision wasn't sent. Review it and decide again."
    private let service: any OwnerApprovalServing
    private var scope: String
    private var owner: String
    /// Work under an older credential or list is ignored.
    private var generation = 0
    /// Decisions made before a reset or Undo are dropped. A renewed credential keeps them.
    private var epoch = 0
    /// The credential was renewed: the list must be read again before a card can be prepared.
    private var stale = false
    private var renewalReloads = 0
    /// The app was left while a decision was on its way.
    private var away = false
    private var scopeSubscription: AnyCancellable?
    init(service: any OwnerApprovalServing, undoWindow: Duration = .seconds(5)) {
        self.service = service
        self.undoWindow = undoWindow
        scope = service.approvalScope
        owner = service.approvalOwner
        scopeSubscription = service.approvalScopeUpdates.sink { [weak self] _ in
            guard let self else { return }
            if service.approvalOwner == owner { return renewed() }
            let interrupted = held != nil
            reset()
            if interrupted { Task { [weak self] in await self?.load() } }
        }
    }
    /// The same owner's credential was renewed, often by preparing a card. Prepared cards are
    /// void, but a decision not confirmed yet still stands: `run` prepares a fresh card for it.
    private func renewed() {
        scope = service.approvalScope
        generation += 1
        review = nil
        busy = false
        stale = true
        // `run` reads the list again itself. Bounded, in case the server refuses every renewal.
        guard leaving.isEmpty, renewalReloads < 2 else { return }
        renewalReloads += 1
        Task { [weak self] in await self?.load() }
    }
    private func current(_ started: Int) -> Bool {
        guard generation == started else { return false }
        guard scope == service.approvalScope else { reset(); return false }
        return !Task.isCancelled
    }

    func reset() {
        // Another account or workspace drops an unsent decision. Say so once the list is back.
        unsent = held != nil || unsent
        scope = service.approvalScope
        owner = service.approvalOwner
        generation += 1
        epoch += 1
        stale = false
        review = nil
        clearHeld()
        items = []
        done = []
        updatedAt = nil
        supportsDecisions = false
        notice = nil
        busy = false
        truncated = false
        needsRefresh = true
    }
    func discard() {
        // Also invalidate a preparation that is still in flight.
        generation += 1
        epoch += 1
        review = nil
        busy = false
        clearHeld()
    }
    private func clearHeld() {
        held = nil
        leaving = []
        countdown?.cancel()
    }

    /// The one way a card decides. The row leaves at once and Undo shows; after the
    /// window, the prepared single-use card is confirmed. The tap, swipe or Submit is the
    /// person's decision: there is no second confirmation step. Another decision, or leaving
    /// the app, ends the window early and sends the earlier one.
    func decide(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String? = nil, choiceIDs: [String]? = nil) async {
        let answer = answer?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard current(generation), canDecide, items.contains(item), !leaving.contains(item.id),
              item.permits(decision, answer: answer, choiceIDs: choiceIDs, now: .now) else { return }
        let entry = Held(item: item, decision: decision, answer: answer, choiceIDs: choiceIDs)
        let started = epoch
        let deadline = ContinuousClock.now + undoWindow
        held = entry
        leaving.insert(item.id)
        unsent = false
        countdown?.cancel()
        // One at a time: each card is prepared and confirmed before the next is prepared.
        let previous = tail
        let task = Task { [weak self] in
            await previous?.value
            await self?.run(entry, started: started, deadline: deadline)
        }
        tail = task
        await task.value
    }
    private func run(_ entry: Held, started: Int, deadline: ContinuousClock.Instant) async {
        let id = entry.item.id
        func dropped() -> Bool { epoch != started || !leaving.contains(id) }
        defer { if running?.id == entry.id { running = nil } }
        // A renewed credential voids the card, not the decision. Nothing was confirmed yet, so
        // read the list again and prepare a fresh card.
        for _ in 0..<3 {
            // The periodic refresh may be in flight; a decision waits for it rather than being lost.
            while busy, !dropped() { try? await Task.sleep(for: .milliseconds(20)) }
            guard !dropped() else { return }
            running = entry
            if stale || needsRefresh {
                await fetch()
                guard !dropped() else { return }
                if stale { continue }
                guard !needsRefresh else { return release(entry) }
            }
            // Settled elsewhere: there is nothing left to send.
            guard let item = items.first(where: { $0.id == id }) else { return release(entry) }
            guard item.action_digest == entry.item.action_digest else {
                release(entry)
                notice = Self.changedNotice
                return
            }
            await queue(item, decision: entry.decision, answer: entry.answer, choiceIDs: entry.choiceIDs)
            guard !dropped() else { return }
            if stale { continue }
            guard review?.card.request.id == id else {
                release(entry)
                if notice == nil { notice = Self.changedNotice }
                return
            }
            if held?.id == entry.id {
                let wait = Task { _ = try? await Task.sleep(until: deadline, clock: .continuous) }
                countdown = wait
                await wait.value
            }
            guard !dropped() else { return }
            if stale { continue }
            await confirm()
            guard !dropped() else { return }
            guard stale else { return release(entry) }
            // Renewed while the confirmation was on its way, so its answer was discarded. Read
            // what the server recorded; never send the decision twice.
            await fetch()
            guard !dropped() else { return }
            release(entry)
            if items.contains(where: { $0.id == id }) { notice = Self.unsentNotice }
            else if !needsRefresh { _ = try? await detail(id) }
            return
        }
        release(entry)
        notice = Self.unsentNotice
    }
    private func release(_ entry: Held) {
        leaving.remove(entry.item.id)
        if held?.id == entry.id { held = nil }
    }
    /// Takes back the decision the toast names. One already on its way isn't affected,
    /// so a tap that lands as the window closes can't hide what was sent.
    func undo() {
        guard let entry = held else { return }
        if running?.id == entry.id || review?.card.request.id == entry.item.id { discard() }
        else { release(entry) }
    }
    /// Leaving the app ends Undo. The person has decided, so the decision is sent rather than
    /// dropped; only then are the list and its capabilities forgotten.
    func leave() async {
        guard !leaving.isEmpty else { return reset() }
        let sending = leaving
        away = true
        held = nil
        countdown?.cancel()
        await tail?.value
        guard away else { return }
        away = false
        let failed = items.contains { sending.contains($0.id) }
        reset()
        unsent = unsent || failed
    }
    func resume() async {
        away = false
        await tail?.value
        await load()
    }
    func load() async {
        // A refresh would drop a prepared card, so it waits for every decision on its way.
        guard !busy, leaving.isEmpty, current(generation) else { return }
        await fetch()
    }
    private func fetch() async {
        guard !busy, current(generation) else { return }
        review = nil
        busy = true
        let started = generation
        defer { if generation == started { busy = false } }
        do {
            let response = try await service.loadApprovalInbox()
            guard current(started) else { return }
            guard Set(response.items.map(\.id)).count == response.items.count else { throw OwnerApprovalFailure.invalidResponse }
            items = response.items.filter { $0.status == "pending" }
            for item in response.items where ["approved", "denied", "answered"].contains(item.status) { remember(item) }
            supportsDecisions = response.supportsConfirmation
            truncated = response.truncated
            needsRefresh = false
            stale = false
            renewalReloads = 0
            updatedAt = .now
            notice = !supportsDecisions ? OwnerApprovalFailure.unavailable.localizedDescription : unsent ? Self.unsentNotice : nil
        } catch {
            guard current(started) else { return }
            items = []
            supportsDecisions = false
            needsRefresh = true
            stale = false
            if (error as? OwnerApprovalFailure)?.requiresSignIn == true { done = []; updatedAt = nil }
            notice = (error as? OwnerApprovalFailure)?.localizedDescription ?? OwnerApprovalFailure.http(503).localizedDescription
        }
    }
    /// Detail is re-read from the same human route before presenting its actions.
    /// Refreshing cannot carry a response across a sign-out or token rotation.
    func detail(_ id: String) async throws -> OwnerApprovalRequest {
        let started = (epoch: epoch, generation: generation)
        do { return try await read(id) }
        catch is CancellationError where epoch == started.epoch && generation != started.generation && !Task.isCancelled {
            // Only the credential was renewed.
            return try await read(id)
        }
    }
    private func read(_ id: String) async throws -> OwnerApprovalRequest {
        let started = generation
        guard current(started), review?.card.request.id != id else { throw CancellationError() }
        let item: OwnerApprovalRequest
        do { item = try await service.getApprovalRequest(id) }
        catch {
            guard current(started) else { throw CancellationError() }
            if (error as? OwnerApprovalFailure)?.requiresSignIn == true {
                reset()
                notice = (error as? OwnerApprovalFailure)?.localizedDescription
            }
            throw error
        }
        guard current(started), review?.card.request.id != id else { throw CancellationError() }
        guard item.id == id else { throw OwnerApprovalFailure.invalidResponse }
        if item.status == "pending" {
            if let index = items.firstIndex(where: { $0.id == id }) { items[index] = item }
        } else {
            items.removeAll { $0.id == id }
            if ["approved", "denied", "answered"].contains(item.status) { remember(item) }
        }
        return item
    }
    func queue(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String? = nil, choiceIDs: [String]? = nil, now: Date = .now) async {
        guard !busy, current(generation), review == nil, !needsRefresh, supportsDecisions, items.contains(item) else { return }
        let answer = answer?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard item.permits(decision, answer: answer, choiceIDs: choiceIDs, now: now) else { return }
        busy = true
        notice = nil
        let started = generation
        defer { if generation == started { busy = false } }
        do {
            let card = try await service.prepareApproval(item, decision: decision, answer: answer, choiceIDs: choiceIDs)
            guard current(started) else { return }
            guard card.validates(for: item, decision: decision, answer: answer, choiceIDs: choiceIDs, now: .now) else { throw OwnerApprovalFailure.invalidResponse }
            review = Review(card: card, answer: answer, choiceIDs: choiceIDs)
        } catch {
            guard current(started) else { return }
            await reconcile(item.id, error: error, started: started)
        }
    }
    func confirm(now: Date = .now) async {
        guard !busy, current(generation), let queued = review else { return }
        // Spend the local capability before the first await. Double taps cannot reuse it.
        review = nil
        // Past this point there is nothing to undo. The row stays away until the result is known.
        if held?.item.id == queued.card.request.id { held = nil }
        let confirming = generation
        defer { if generation == confirming { leaving.remove(queued.card.request.id) } }
        guard queued.card.validates(for: queued.card.request, decision: queued.card.decision, answer: queued.answer, choiceIDs: queued.choiceIDs, now: now) else {
            notice = "This card expired. Queue the decision again for a fresh card."
            return
        }
        busy = true
        let started = generation
        defer { if generation == started { busy = false } }
        do {
            let response = try await service.confirmApproval(queued.card)
            guard current(started) else { return }
            let expected = queued.card.decision == .approve ? "approved" : queued.card.decision == .deny ? "denied" : "answered"
            guard response.id == queued.card.request.id, response.status == expected,
                  queued.choiceIDs == nil || response.answeredChoiceIDs == OwnerApprovalWire.ordered(queued.choiceIDs, in: queued.card.request) else { throw OwnerApprovalFailure.invalidResponse }
            items.removeAll { $0.id == response.id }
            remember(response)
            updatedAt = .now
            notice = "Decision confirmed: \(expected)."
        } catch {
            guard current(started) else { return }
            await reconcile(queued.card.request.id, error: error, started: started)
        }
    }
    private func reconcile(_ id: String, error: Error, started: Int) async {
        review = nil
        if let failure = error as? OwnerApprovalFailure, failure.requiresSignIn {
            items = []
            done = []
            updatedAt = nil
            supportsDecisions = false
            needsRefresh = true
            notice = failure.localizedDescription
            return
        }
        // A conflict may concern only the card; a lost response may mean it committed.
        // Read the request's current state. Never automatically replay a decision POST.
        do {
            let item = try await service.getApprovalRequest(id)
            guard current(started) else { return }
            guard item.id == id else { throw OwnerApprovalFailure.invalidResponse }
            if let index = items.firstIndex(where: { $0.id == id }) {
                if item.status == "pending" { items[index] = item } else { items.remove(at: index); remember(item) }
            }
            updatedAt = .now
            if let failure = error as? OwnerApprovalFailure, case .http(429) = failure { needsRefresh = true }
            notice = item.status == "pending"
                ? ((error as? OwnerApprovalFailure)?.localizedDescription ?? "Decision not confirmed. Review and queue a fresh card.")
                : "Request is now \(OwnerApprovalText.visible(item.status))."
        } catch let failure as OwnerApprovalFailure where failure.requiresSignIn {
            guard current(started) else { return }
            items = []
            done = []
            updatedAt = nil
            supportsDecisions = false
            needsRefresh = true
            notice = failure.localizedDescription
        } catch {
            guard current(started) else { return }
            needsRefresh = true
            notice = "Could not verify the request's current state. Refresh before deciding again."
        }
    }
    private func remember(_ item: OwnerApprovalRequest) {
        guard ["approved", "denied", "answered"].contains(item.status) else { return }
        done.removeAll { $0.id == item.id }
        done.insert(item, at: 0)
    }
}

/// Display-only layout. Canonical request fields and confirmation digests remain unchanged.
struct OwnerApprovalPrompt {
    let headline: String
    let body: String?
    init(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let lines = trimmed.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
        let first = String(lines.first ?? "")
        if first.count > 120 {
            let prefix = String(first.prefix(120))
            let boundary = prefix.lastIndex(of: " ") ?? prefix.endIndex
            headline = String(prefix[..<boundary]) + "…"
            body = trimmed
        } else {
            headline = first
            let rest = lines.count > 1 ? String(lines[1]).trimmingCharacters(in: .whitespacesAndNewlines) : ""
            body = rest.isEmpty ? nil : rest
        }
    }
}

enum OwnerApprovalText {
    /// Agent prose may contain actual newlines or escaped newlines. Decode only
    /// those separators, in one pass; keep other control/bidi characters visible.
    static func prose(_ value: String) -> String {
        let separators = ["\\u{000A}", "\\u{000a}", "\\u{000D}", "\\u{000d}", "\\n", "\\r"]
        var remainder = value[...]
        var normalized = ""
        while !remainder.isEmpty {
            if let separator = separators.first(where: { remainder.hasPrefix($0) }) {
                normalized += separator == "\\r" || separator.lowercased() == "\\u{000d}" ? "\r" : "\n"
                remainder = remainder.dropFirst(separator.count)
            } else {
                normalized.append(remainder.removeFirst())
            }
        }
        return normalized.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .components(separatedBy: "\n").map(visible).joined(separator: "\n")
    }

    /// The whole answer: the picked labels in the request's own order, then the words typed
    /// beside them. nil when there is neither.
    static func answerLabel(_ answer: String?, choiceIDs: [String]?, of request: OwnerApprovalRequest) -> String? {
        let parts = picked(choiceIDs, of: request).map(\.label) + [answer].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }

    /// The same answer, a line per choice with its description, then the typed words.
    static func answerLines(_ answer: String?, choiceIDs: [String]?, of request: OwnerApprovalRequest) -> [String] {
        picked(choiceIDs, of: request).map(choiceLine) + [answer].compactMap { $0 }
    }

    /// "Label — what it means", or the label alone.
    static func choiceLine(_ choice: OwnerApprovalRequest.Choice) -> String {
        choice.description.map { choice.label + " — " + $0 } ?? choice.label
    }

    private static func picked(_ ids: [String]?, of request: OwnerApprovalRequest) -> [OwnerApprovalRequest.Choice] {
        guard let ids, let options = request.structuredChoices else { return [] }
        return options.filter { ids.contains($0.id) }
    }

    /// Where the agent says the question was asked: "Agent reports: Codex · session 019b2f4e… · Bash · relay-app".
    /// The desktop apps' `OwnerInbox.sourceLine` matches.
    static func sourceLine(_ source: OwnerApprovalRequest.Source?) -> String? {
        guard let source else { return nil }
        var parts: [String] = []
        if let harness = source.harness { parts.append(harnessName(harness)) }
        if let session = source.session_id { parts.append("session \(session.prefix(8))\(session.count > 8 ? "…" : "")") }
        if let tool = source.tool { parts.append(tool) }
        if let cwd = source.cwd_label { parts.append(cwd) }
        return parts.isEmpty ? nil : "Agent reports: " + visible(parts.joined(separator: " · "))
    }

    static func harnessName(_ harness: String) -> String {
        switch harness.lowercased().replacingOccurrences(of: "-", with: "_").replacingOccurrences(of: " ", with: "_") {
        case "codex": "Codex"
        case "claude", "claude_code": "Claude Code"
        case "cursor": "Cursor"
        case "copilot": "Copilot"
        case "devin": "Devin"
        case "gemini": "Gemini"
        case "grok": "Grok"
        case "opencode", "open_code": "OpenCode"
        case "antigravity": "Antigravity"
        default: harness
        }
    }

    /// Expose control/bidi characters instead of allowing them to disguise an exact target.
    static func visible(_ value: String) -> String {
        value.unicodeScalars.map { scalar in
            let n = scalar.value
            if n < 0x20 || (0x7F...0x9F).contains(n) || n == 0x061C || n == 0x200E || n == 0x200F ||
                (0x202A...0x202E).contains(n) || (0x2066...0x2069).contains(n) {
                return String(format: "\\u{%04X}", n)
            }
            return String(scalar)
        }.joined()
    }
}
