import Foundation
import Observation
import RelayDesktopCore

/// The audience labels the sessions table and the session header show,
/// read for the rows on screen (each row asks when it appears; the asks of
/// one moment go in one call) and kept for the account shown. A change in
/// the "Who can read" section replaces its session's label, and bumps the
/// session's revision so its group chips read again.
/// `gtk/src/ui/agent_chats/table/labels.rs` does the same.
@MainActor
@Observable
final class SessionAudienceLabelStore {
    private(set) var cache = SessionAudienceLabelCache()
    private(set) var revisions: [String: Int] = [:]
    @ObservationIgnored private var pending: [String] = []
    @ObservationIgnored private var flushing = false
    /// An older core has no labels: none are asked for again.
    @ObservationIgnored private var unsupported = false

    func label(_ sessionID: String, identity: String) -> String? { cache.label(identity, sessionID) }

    /// The uploaded session `row` is, when it can have a label.
    static func sessionID(_ row: LocalSessionRow) -> String? {
        row.upload.flatMap { SessionAccessGroups.shows($0) ? $0.sessionId : nil }
    }
    func revision(_ sessionID: String) -> Int { revisions[sessionID] ?? 0 }

    /// Asks for `sessionID`'s label unless it was asked for already.
    func request(_ sessionID: String, identity: String, client: CoreClient) {
        pending.append(sessionID)
        guard !flushing else { return }
        flushing = true
        Task { @MainActor in
            // Rows that appear together are asked for together.
            await Task.yield()
            flushing = false
            let shown = pending
            pending = []
            await ask(shown, identity: identity, client: client)
        }
    }

    func ask(_ shown: [String], identity: String, client: CoreClient) async {
        guard !unsupported else { return }
        let wanted = cache.wanted(identity, shown)
        guard !wanted.isEmpty else { return }
        let answer: SessionAudienceLabels
        do {
            answer = try await client.sessionsAudienceLabels(SessionAudienceLabelsParams(sessionIds: wanted))
        } catch {
            unsupported = (error as? CoreError)?.kind == ErrorKind.methodNotFound.rawValue
            answer = SessionAudienceLabels(labels: [])
        }
        cache.answered(identity, asked: wanted, answer)
    }

    func set(_ sessionID: String, label: String?, identity: String) {
        cache.set(identity, sessionID, label)
    }

    func changed(_ sessionID: String) { revisions[sessionID, default: 0] += 1 }
}
