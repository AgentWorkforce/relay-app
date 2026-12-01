import Foundation

/// The two macOS message composers use the same account-bound draft rules.
/// A failed reply from an old account is recovered only when that account
/// returns; it never writes into the account currently on screen.
@MainActor
struct ComposerDraftFlow {
    struct Attempt {
        let body: String
        let account: UUID
        let scope: RelayModel.SendAccountScope?
        let endpoint: String
    }

    var text = ""
    var error: String?
    var sending = false

    var canSend: Bool {
        !sending && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    mutating func accountChanged(from previous: RelayModel.SendAccountScope?,
                                 endpoint: String, relay: RelayModel) {
        relay.saveInterruptedDraft(text, account: previous, endpoint: endpoint)
        text = ""
        error = nil
        recover(at: endpoint, relay: relay)
    }

    mutating func recover(at endpoint: String, relay: RelayModel) {
        guard text.isEmpty, let draft = relay.takeInterruptedDraft(at: endpoint) else { return }
        text = draft.text
        if draft.sendUnconfirmed {
            let detail = draft.failure.map {
                " (\($0.trimmingCharacters(in: CharacterSet(charactersIn: ".!?"))))"
            } ?? ""
            error = "The earlier send was not confirmed\(detail). Check the conversation before resending."
        }
    }

    mutating func begin(to endpoint: String, relay: RelayModel) -> Attempt? {
        guard canSend, !RelayModel.endpoint(endpoint).isEmpty else { return nil }
        sending = true
        error = nil
        let attempt = Attempt(body: text, account: relay.sendAccountToken,
                              scope: relay.sendAccountScope, endpoint: endpoint)
        text = ""
        return attempt
    }

    mutating func complete(_ result: RelayModel.SendMessageResult, attempt: Attempt, relay: RelayModel) {
        defer { sending = false }
        guard attempt.account == relay.sendAccountToken else {
            if relay.sendAccountScope == attempt.scope { recover(at: attempt.endpoint, relay: relay) }
            return
        }
        switch result {
        case .sent, .accountChanged: break
        case .failed(let failure):
            error = failure
            if text.isEmpty { text = attempt.body }
        }
    }
}
