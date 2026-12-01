import Foundation

/// Shared by the message sheet and the transcript composer. The owner of
/// visible text is recorded when it is entered or recovered, so a late send
/// completion cannot save A's recovered text as B's draft.
@MainActor
struct ComposerDraftFlow {
    struct Attempt {
        let body: String
        let account: UUID
        let scope: RelayModel.SendAccountScope?
        let endpoint: String
    }

    private(set) var text = ""
    private(set) var error: String?
    private(set) var sending = false
    private var visibleScope: RelayModel.SendAccountScope?
    private var visibleEndpoint: String?
    private var visibleSendUnconfirmed = false
    private var visibleFailure: String?
    private var isPresented = false

    var canSend: Bool {
        !sending && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    // Return may be the event that mounts a recovered draft. Only the Send
    // button can retry a message whose earlier delivery is uncertain.
    var canSubmitWithReturn: Bool { canSend && !visibleSendUnconfirmed }

    mutating func appear(at endpoint: String, relay: RelayModel) {
        isPresented = true
        recover(at: endpoint, relay: relay)
    }

    mutating func disappear(at endpoint: String, relay: RelayModel) {
        saveVisibleDraft(at: endpoint, relay: relay)
        isPresented = false
        text = ""
        error = nil
        visibleSendUnconfirmed = false
        visibleFailure = nil
    }

    mutating func edit(_ value: String, at endpoint: String, relay: RelayModel) {
        switchScopeIfNeeded(at: endpoint, relay: relay)
        text = value
    }

    mutating func accountChanged(at endpoint: String, relay: RelayModel) {
        recover(at: endpoint, relay: relay)
    }

    mutating func recover(at endpoint: String, relay: RelayModel) {
        guard isPresented else { return }
        switchScopeIfNeeded(at: endpoint, relay: relay)
        guard text.isEmpty, let draft = relay.takeInterruptedDraft(at: endpoint) else { return }
        text = draft.text
        visibleSendUnconfirmed = draft.sendUnconfirmed
        visibleFailure = draft.failure
        let detail = draft.failure.map {
            " (\($0.trimmingCharacters(in: CharacterSet(charactersIn: ".!?"))))"
        } ?? ""
        if draft.sendUnconfirmed {
            error = "The earlier send was not confirmed\(detail). Check the conversation before resending."
        } else if draft.failure != nil {
            error = "The earlier send did not start\(detail). Review before sending."
        }
    }

    private mutating func switchScopeIfNeeded(at raw: String, relay: RelayModel) {
        let endpoint = RelayModel.endpoint(raw)
        let scope = relay.sendAccountScope
        guard visibleScope != scope || visibleEndpoint != endpoint else { return }
        saveVisibleDraft(at: endpoint, relay: relay)
        text = ""
        error = nil
        visibleSendUnconfirmed = false
        visibleFailure = nil
        visibleScope = scope
        visibleEndpoint = endpoint
    }

    private func saveVisibleDraft(at endpoint: String, relay: RelayModel) {
        relay.saveInterruptedDraft(text, account: visibleScope,
                                   endpoint: visibleEndpoint ?? RelayModel.endpoint(endpoint),
                                   sendUnconfirmed: visibleSendUnconfirmed, failure: visibleFailure)
    }

    mutating func begin(to endpoint: String, relay: RelayModel) -> Attempt? {
        guard isPresented else { return nil }
        recover(at: endpoint, relay: relay)
        guard canSend, !RelayModel.endpoint(endpoint).isEmpty else { return nil }
        sending = true
        error = nil
        let attempt = Attempt(body: text, account: relay.sendAccountToken,
                              scope: relay.sendAccountScope, endpoint: RelayModel.endpoint(endpoint))
        text = ""
        visibleSendUnconfirmed = false
        visibleFailure = nil
        return attempt
    }

    mutating func complete(_ result: RelayModel.SendMessageResult, attempt: Attempt,
                           at currentEndpoint: String, relay: RelayModel) {
        defer { sending = false }
        guard isPresented else {
            switch result {
            case .failed(let failure):
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          sendUnconfirmed: true, failure: failure)
            case .notSubmitted(let failure):
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          failure: failure)
            case .sent, .accountChanged: break
            }
            return
        }
        // Status changes may have reached the model before SwiftUI's
        // onChange callback. Save B's visible text under B before recovering A.
        recover(at: currentEndpoint, relay: relay)
        guard attempt.account == relay.sendAccountToken else { return }
        guard RelayModel.endpoint(currentEndpoint) == attempt.endpoint else {
            switch result {
            case .failed(let failure):
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          sendUnconfirmed: true, failure: failure)
            case .notSubmitted(let failure):
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          failure: failure)
            case .sent, .accountChanged: break
            }
            return
        }
        switch result {
        case .sent, .accountChanged: break
        case .failed(let failure):
            if text.isEmpty {
                error = failure
                text = attempt.body
                visibleSendUnconfirmed = true
                visibleFailure = failure
            } else {
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          sendUnconfirmed: true, failure: failure)
            }
        case .notSubmitted(let failure):
            if text.isEmpty {
                error = failure
                text = attempt.body
                visibleFailure = failure
            } else {
                relay.saveInterruptedDraft(attempt.body, account: attempt.scope, endpoint: attempt.endpoint,
                                          failure: failure)
            }
        }
    }
}
