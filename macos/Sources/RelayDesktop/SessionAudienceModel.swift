import Foundation
import Observation
import RelayDesktopCore

/// The selected uploaded session's audience (`sessions.audience`): who reads
/// it and the changes its owner may make. The core reads and changes it;
/// this keeps the answer for the session shown, drops answers for one shown
/// before, and keeps the session's label current.
/// `gtk/src/ui/transcript/audience.rs` does the same.
@MainActor
@Observable
final class SessionAudienceModel {
    private(set) var section: SessionAudienceSection = .hidden
    @ObservationIgnored private let client: CoreClient
    @ObservationIgnored private let labels: SessionAudienceLabelStore?
    @ObservationIgnored private var sessionID: String?
    @ObservationIgnored private var identity = ""
    @ObservationIgnored private var answer: SessionAudienceAnswer?
    @ObservationIgnored private var generation = 0

    init(client: CoreClient, labels: SessionAudienceLabelStore? = nil) {
        self.client = client
        self.labels = labels
    }

    /// Shows `sessionID`'s audience for the account `identity`, reading it
    /// unless it is already shown. `nil` hides the section.
    func show(_ sessionID: String?, identity: String = "") async {
        guard sessionID != self.sessionID || identity != self.identity else { return }
        self.sessionID = sessionID
        self.identity = identity
        answer = nil
        generation += 1
        guard sessionID != nil else {
            section = .hidden
            return
        }
        await reload()
    }

    /// Reads the shown session's audience again: for Try again, or after a
    /// group chip changed.
    func reload() async {
        if answer?.audience == nil { section = .loading }
        await send(nil)
    }

    /// Makes one change. Returns whether it was made.
    @discardableResult
    func perform(_ action: SessionAudienceAction, email: String? = nil, userID: String? = nil) async -> Bool {
        guard let answer, answer.audience != nil, !isBusy else { return false }
        section = .of(answer, busy: true)
        return await send(action, email: email, userID: userID)
    }

    var isBusy: Bool {
        if case .shown(_, _, true) = section { return true }
        return false
    }

    @discardableResult
    private func send(_ action: SessionAudienceAction?, email: String? = nil, userID: String? = nil) async -> Bool {
        guard let sessionID else { return false }
        let asked = generation
        let answer: SessionAudienceAnswer
        do {
            if let action {
                answer = try await client.sessionsAudienceChange(
                    SessionAudienceChange(action: action, email: email, sessionId: sessionID, userId: userID))
            } else {
                answer = try await client.sessionsAudience(SessionAudienceParams(sessionId: sessionID))
            }
        } catch {
            guard asked == generation else { return false }
            // An older core has no session audience: nothing to show.
            if (error as? CoreError)?.kind == ErrorKind.methodNotFound.rawValue {
                section = .hidden
                return false
            }
            answer = SessionAudienceAnswer(code: "unavailable", message: SessionAudienceCopy.unavailable, ok: false)
        }
        guard asked == generation else { return false }
        // A change that failed and could not be read again leaves the
        // audience shown, with why.
        let kept = SessionAudienceAnswer(audience: answer.audience ?? self.answer?.audience, code: answer.code,
                                         message: answer.message, ok: answer.ok)
        self.answer = kept
        section = .of(kept, busy: false)
        if let audience = answer.audience {
            labels?.set(sessionID, label: audience.label, identity: identity)
            // A change may have added or removed groups: the chips read again.
            if action != nil { labels?.changed(sessionID) }
        } else if ["not_owner", "not_found", "not_configured"].contains(answer.code ?? "") {
            labels?.set(sessionID, label: nil, identity: identity)
        }
        return answer.ok
    }
}
