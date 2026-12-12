import Foundation
import Combine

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
    // V1 currently projects null. Do not guess future option IDs or answer semantics.
    let choices: OwnerApprovalJSON?
    let decided_at: Date?
    let answered_at: Date?
    var id: String { request_id }

    // Legacy staging cards remain readable, but missing digests never permit a decision.
    private enum CodingKeys: String, CodingKey {
        case kind, request_id, status, severity, requester, created_at, expires_at, action_digest, approve_url
        case actions, note, single_use, replacement_required, question, choices, decided_at, answered_at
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
        decided_at = try box.decodeIfPresent(Date.self, forKey: .decided_at)
        answered_at = try box.decodeIfPresent(Date.self, forKey: .answered_at)
    }

    var title: String {
        if let question { return OwnerApprovalText.visible(question) }
        return actions?.map { OwnerApprovalText.visible($0.class.capitalized + " · " + $0.target) }.joined(separator: "\n") ?? "Approval request"
    }
    var settledAt: Date? { decided_at ?? answered_at }

    func permits(_ decision: OwnerApprovalDecision, answer: String?, now: Date) -> Bool {
        guard status == "pending", expires_at.map({ $0 > now }) ?? true,
              Self.matches(action_digest, "^[a-f0-9]{64}$") else { return false }
        switch (kind, decision) {
        case ("approval", .approve), ("approval", .deny):
            guard Self.matches(id, "^apq_[A-Za-z0-9]{8,64}$"), let actions, !actions.isEmpty,
                  actions.allSatisfy({ !$0.class.isEmpty && !$0.target.isEmpty }) else { return false }
            return decision == .deny || (single_use == true && replacement_required != true)
        case ("question", .answer):
            guard Self.matches(id, "^huq_[A-Za-z0-9]{8,64}$"), question?.isEmpty == false,
                  choices == nil || choices == .null, let answer, !answer.isEmpty,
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

    func validates(for original: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?, now: Date) -> Bool {
        request.id == original.id && action_digest == original.action_digest && request.action_digest == action_digest &&
        request.actions == original.actions && request.question == original.question && request.choices == original.choices &&
        self.decision == decision && request.permits(decision, answer: answer, now: now) &&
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
    static func prepare(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?) -> [String: Any] {
        var body: [String: Any] = ["decision": decision.rawValue, "action_digest": item.action_digest]
        if decision == .answer, let answer { body["answer"] = answer }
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
    func loadApprovalInbox() async throws -> OwnerApprovalEnvelope
    func getApprovalRequest(_ id: String) async throws -> OwnerApprovalRequest
    func prepareApproval(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String?) async throws -> OwnerApprovalConfirmation
    func confirmApproval(_ card: OwnerApprovalConfirmation) async throws -> OwnerApprovalRequest
}

@MainActor final class OwnerApprovalInbox: ObservableObject {
    struct Review: Identifiable {
        let card: OwnerApprovalConfirmation
        let answer: String?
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
    private let service: any OwnerApprovalServing
    private let scope: String
    private var generation = 0
    init(service: any OwnerApprovalServing) { self.service = service; scope = service.approvalScope }
    private func current(_ started: Int) -> Bool {
        guard generation == started else { return false }
        guard scope == service.approvalScope else { reset(); return false }
        return !Task.isCancelled
    }

    func reset() {
        generation += 1
        review = nil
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
    }
    func load() async {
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
            updatedAt = .now
            notice = supportsDecisions ? nil : OwnerApprovalFailure.unavailable.localizedDescription
        } catch {
            guard current(started) else { return }
            items = []
            supportsDecisions = false
            needsRefresh = true
            if (error as? OwnerApprovalFailure)?.requiresSignIn == true { done = []; updatedAt = nil }
            notice = (error as? OwnerApprovalFailure)?.localizedDescription ?? OwnerApprovalFailure.http(503).localizedDescription
        }
    }
    func queue(_ item: OwnerApprovalRequest, decision: OwnerApprovalDecision, answer: String? = nil, now: Date = .now) async {
        guard !busy, current(generation), review == nil, !needsRefresh, supportsDecisions, items.contains(item) else { return }
        let answer = answer?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard item.permits(decision, answer: answer, now: now) else { return }
        busy = true
        notice = nil
        let started = generation
        defer { if generation == started { busy = false } }
        do {
            let card = try await service.prepareApproval(item, decision: decision, answer: answer)
            guard current(started) else { return }
            guard card.validates(for: item, decision: decision, answer: answer, now: .now) else { throw OwnerApprovalFailure.invalidResponse }
            review = Review(card: card, answer: answer)
        } catch {
            guard current(started) else { return }
            await reconcile(item.id, error: error, started: started)
        }
    }
    func confirm(now: Date = .now) async {
        guard !busy, current(generation), let queued = review else { return }
        // Spend the local capability before the first await. Double taps cannot reuse it.
        review = nil
        guard queued.card.validates(for: queued.card.request, decision: queued.card.decision, answer: queued.answer, now: now) else {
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
            guard response.id == queued.card.request.id, response.status == expected else { throw OwnerApprovalFailure.invalidResponse }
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

enum OwnerApprovalText {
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
