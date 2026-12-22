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
    let single_use: Bool?
    let replacement_required: Bool?
    let question: String?
    struct Choice: Equatable, Identifiable { let id: String; let label: String }
    let choices: OwnerApprovalJSON?
    let choice_id: String?
    /// Preserve wire order; malformed or future shapes stay read-only.
    var structuredChoices: [Choice]? {
        guard case .array(let values) = choices, (2...10).contains(values.count) else { return nil }
        var result: [Choice] = []
        for value in values {
            guard case .object(let fields) = value, Set(fields.keys) == ["id", "label"],
                  case .string(let id) = fields["id"], case .string(let label) = fields["label"],
                  Self.matches(id, "^[A-Za-z0-9_-]{1,64}$"), !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  label.utf16.count <= 200, !label.contains("\0"), !result.contains(where: { $0.id == id }) else { return nil }
            result.append(Choice(id: id, label: label))
        }
        return result
    }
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
        single_use = try box.decodeIfPresent(Bool.self, forKey: .single_use)
        replacement_required = try box.decodeIfPresent(Bool.self, forKey: .replacement_required)
        question = try box.decodeIfPresent(String.self, forKey: .question)
        choices = try box.decodeIfPresent(OwnerApprovalJSON.self, forKey: .choices)
        choice_id = try box.decodeIfPresent(String.self, forKey: .choice_id)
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

    func permits(_ decision: OwnerApprovalDecision, answer: String?, choiceID: String? = nil, now: Date) -> Bool {
        guard status == "pending", expires_at.map({ $0 > now }) ?? true,
              Self.matches(action_digest, "^[a-f0-9]{64}$") else { return false }
        switch (kind, decision) {
        case ("approval", .approve), ("approval", .deny):
            guard choiceID == nil, Self.matches(id, "^apq_[A-Za-z0-9]{8,64}$"), let actions, !actions.isEmpty,
                  actions.allSatisfy({ !$0.class.isEmpty && !$0.target.isEmpty }) else { return false }
            return decision == .deny || (single_use == true && replacement_required != true)
        case ("question", .answer):
            guard Self.matches(id, "^huq_[A-Za-z0-9]{8,64}$"), question?.isEmpty == false else { return false }
            if choices != nil && choices != .null {
                return answer == nil && choiceID.map { selected in structuredChoices?.contains { $0.id == selected } == true } == true
            }
            guard choiceID == nil, let answer, !answer.isEmpty,
                  answer.utf16.count <= 4000, !answer.contains("\0") else { return false }
            return true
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

    init(confirmation_id: String, confirmation_token: String, expires_at: Date, decision: OwnerApprovalDecision,
         action_digest: String, request: OwnerApprovalRequest, choice_id: String? = nil) {
        self.confirmation_id = confirmation_id
        self.confirmation_token = confirmation_token
        self.expires_at = expires_at
        self.decision = decision
        self.action_digest = action_digest
        self.request = request
        self.choice_id = choice_id
    }

    func validates(for original: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceID: String? = nil, now: Date) -> Bool {
        request.id == original.id && request.action_digest == original.action_digest && self.choice_id == choiceID &&
        action_digest == OwnerApprovalWire.confirmationDigest(itemDigest: original.action_digest, choiceID: choiceID) &&
        request.actions == original.actions && request.question == original.question && request.choices == original.choices &&
        self.decision == decision && request.permits(decision, answer: answer, choiceID: choiceID, now: now) &&
        OwnerApprovalRequest.matches(confirmation_id, "^icf_[a-f0-9]{32}$") &&
        OwnerApprovalRequest.matches(confirmation_token, "^[a-f0-9]{64}$") && expires_at > now &&
        expires_at <= now.addingTimeInterval(300) && (request.expires_at.map { expires_at <= $0 } ?? true)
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
    static func confirmationDigest(itemDigest: String, choiceID: String?) -> String {
        guard let choiceID else { return itemDigest }
        // IDs and digests are ASCII. This is the backend's compact UTF-8 JSON array.
        let data = try! JSONEncoder().encode(["owner-inbox-v1-choice", itemDigest, choiceID])
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
    static func prepare(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceID: String? = nil) -> [String: Any] {
        var body: [String: Any] = ["decision": decision.rawValue, "action_digest": item.action_digest]
        if decision == .answer {
            if let choiceID { body["choice_id"] = choiceID }
            else if let answer { body["answer"] = answer }
        }
        return body
    }
    static func confirm(_ card: OwnerApprovalConfirmation) -> [String: Any] {
        ["confirmation_token": card.confirmation_token, "action_digest": card.action_digest]
    }
}

enum OwnerApprovalFailure: Error, LocalizedError {
    case http(Int), invalidResponse, unavailable
    var errorDescription: String? {
        switch self {
        case .http(401), .http(403): return "Sign in again with your own account to review approvals."
        case .http(429): return "Too many requests. Wait a minute, then refresh."
        case .http(409): return "This card changed or expired. Refresh and review it again."
        case .http(404): return "This request or confirmation is no longer available."
        case .invalidResponse: return "The server returned an unsupported approval card. Refresh to try again."
        case .unavailable: return "Owner confirmations are not available on this server yet."
        default: return "Could not reach your approval inbox. Refresh to try again."
        }
    }
    var requiresSignIn: Bool { if case .http(let status) = self { return status == 401 || status == 403 }; return false }
}

@MainActor protocol OwnerApprovalServing {
    var approvalScope: String { get }
    var approvalScopeUpdates: AnyPublisher<String, Never> { get }
    func loadApprovalInbox() async throws -> OwnerApprovalEnvelope
    func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest
    func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, choiceID: String?) async throws -> OwnerApprovalConfirmation
    func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest
}

extension OwnerApprovalServing {
    var approvalScopeUpdates: AnyPublisher<String, Never> { Empty().eraseToAnyPublisher() }
}

@MainActor final class OwnerApprovalInbox: ObservableObject {
    struct Review: Identifiable {
        let card: OwnerApprovalConfirmation
        let answer: String?
        let choiceID: String?
        var answerLabel: String? { choiceID.flatMap { id in card.request.structuredChoices?.first { $0.id == id }?.label } ?? answer }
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
        let choiceID: String?
        var needsConfirmation: Bool { item.needsConfirmation }
    }
    @Published private(set) var held: Held?
    /// Rows whose decision is held or on its way. A failed one returns to the list.
    @Published private(set) var leaving: Set<String> = []
    var waiting: [OwnerApprovalRequest] { items.filter { !leaving.contains($0.id) && $0.id != review?.card.request.id } }
    /// The next card can always be decided. A routine decision still in its window is sent at
    /// once; a gated one waiting for its Review goes back to the list unsent (see `decide`).
    var canDecide: Bool { !needsRefresh && supportsDecisions && (review == nil || held != nil) }
    var undoWindow: Duration
    private var running: Held?
    private var tail: Task<Void, Never>?
    private var countdown: Task<Void, Never>?
    private var unsent = false
    private static let unsentNotice = "Your last decision wasn't sent. Review it and decide again."
    private let service: any OwnerApprovalServing
    private var scope: String
    private var generation = 0
    private var scopeSubscription: AnyCancellable?
    init(service: any OwnerApprovalServing, undoWindow: Duration = .seconds(5)) {
        self.service = service
        self.undoWindow = undoWindow
        scope = service.approvalScope
        scopeSubscription = service.approvalScopeUpdates.sink { [weak self] _ in
            guard let self else { return }
            let interrupted = held != nil
            reset()
            // Preparing can itself renew the sign-in. Bring the list back so the person can decide again.
            if interrupted { Task { [weak self] in await self?.load() } }
        }
    }
    private func current(_ started: Int) -> Bool {
        guard generation == started else { return false }
        guard scope == service.approvalScope else { reset(); return false }
        return !Task.isCancelled
    }

    func reset() {
        // Leaving the app or a new credential drops an unsent decision. Say so once the list is back.
        unsent = held != nil || unsent
        scope = service.approvalScope
        generation += 1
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
    /// window, the prepared single-use card is confirmed. Gated actions stop at the
    /// prepared card until the person confirms it. Another decision ends the window early,
    /// and takes the place of a gated one still waiting for its Review: that one returns to
    /// the list unsent, since nothing gated is sent without the Review.
    func decide(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String? = nil, choiceID: String? = nil) async {
        let answer = answer?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard current(generation), canDecide, items.contains(item), !leaving.contains(item.id),
              item.permits(decision, answer: answer, choiceID: choiceID, now: .now) else { return }
        if held?.needsConfirmation == true { undo() }
        let entry = Held(item: item, decision: decision, answer: answer, choiceID: choiceID)
        let started = generation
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
        func dropped() -> Bool { generation != started || !leaving.contains(entry.item.id) }
        // The periodic refresh may be in flight; a decision waits for it rather than being lost.
        while busy, !dropped() { try? await Task.sleep(for: .milliseconds(20)) }
        guard !dropped() else { return }
        running = entry
        defer { if running?.id == entry.id { running = nil } }
        await queue(entry.item, decision: entry.decision, answer: entry.answer, choiceID: entry.choiceID)
        guard !dropped() else { return }
        guard review?.card.request.id == entry.item.id else {
            release(entry)
            if notice == nil { notice = "This request changed. Review it and decide again." }
            return
        }
        if entry.needsConfirmation { return }
        if held?.id == entry.id {
            let wait = Task { _ = try? await Task.sleep(until: deadline, clock: .continuous) }
            countdown = wait
            await wait.value
        }
        guard !dropped() else { return }
        await confirm()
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
    func load() async {
        // A refresh would drop the held card, so it waits for the decision.
        guard !busy, held == nil, current(generation) else { return }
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
            updatedAt = .now
            notice = !supportsDecisions ? OwnerApprovalFailure.unavailable.localizedDescription : unsent ? Self.unsentNotice : nil
        } catch {
            guard current(started) else { return }
            items = []
            supportsDecisions = false
            needsRefresh = true
            if (error as? OwnerApprovalFailure)?.requiresSignIn == true { done = []; updatedAt = nil }
            notice = (error as? OwnerApprovalFailure)?.localizedDescription ?? OwnerApprovalFailure.http(503).localizedDescription
        }
    }
    /// Detail is re-read from the same human route before presenting its actions.
    /// Refreshing cannot carry a response across a sign-out or token rotation.
    func detail(_ id: String) async throws -> OwnerApprovalRequest {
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
    func queue(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String? = nil, choiceID: String? = nil, now: Date = .now) async {
        guard !busy, current(generation), review == nil, !needsRefresh, supportsDecisions, items.contains(item) else { return }
        let answer = answer?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard item.permits(decision, answer: answer, choiceID: choiceID, now: now) else { return }
        busy = true
        notice = nil
        let started = generation
        defer { if generation == started { busy = false } }
        do {
            let card = try await service.prepareApproval(item, decision: decision, answer: answer, choiceID: choiceID)
            guard current(started) else { return }
            guard card.validates(for: item, decision: decision, answer: answer, choiceID: choiceID, now: .now) else { throw OwnerApprovalFailure.invalidResponse }
            review = Review(card: card, answer: answer, choiceID: choiceID)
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
        guard queued.card.validates(for: queued.card.request, decision: queued.card.decision, answer: queued.answer, choiceID: queued.choiceID, now: now) else {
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
                  queued.choiceID == nil || response.choice_id == queued.choiceID else { throw OwnerApprovalFailure.invalidResponse }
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
