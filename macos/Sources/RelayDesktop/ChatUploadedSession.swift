import Foundation
import RelayDesktopCore

/// Follows the uploaded session of an agent on another computer through the
/// core, which answers as soon as the session changes.
@MainActor
@Observable
final class ChatUploadedSession {
    /// The session followed, and whether the page shows it now.
    struct Follow: Hashable {
        let sessionID: String?
        let shown: Bool
    }

    private(set) var timeline = ChatTimeline() {
        didSet { tableBudget.observe(timeline.entries) }
    }
    private(set) var tableBudget = TranscriptTableBudget()
    private(set) var error: String?
    /// Whether the session was read, or could not be.
    private(set) var answered = false
    @ObservationIgnored private var sessionID: String?
    @ObservationIgnored private var revision: String?
    @ObservationIgnored private let client: CoreClient
    @ObservationIgnored private let retry: Duration

    init(client: CoreClient, retry: Duration = .seconds(10)) {
        self.client = client
        self.retry = retry
    }

    /// The session `agent`'s conversation shows, when the roster names one
    /// and this core can follow it.
    static func sessionID(of agent: ChatAgent, client: CoreClient) -> String? {
        client.offers(CoreMethod.sessionsCloudTranscriptFollow) ? agent.uploadedSessionID : nil
    }

    /// Shows the session's changes until the task ends. An answer to a read
    /// begun on an earlier `connection` is dropped and asked for again.
    func follow(_ follow: Follow, connection: () -> Int) async {
        // Gone from the roster for a moment: what was read stays.
        guard let id = follow.sessionID else { return }
        if id != sessionID {
            sessionID = id
            revision = nil
            tableBudget = TranscriptTableBudget()
            timeline.clear()
            error = nil
            answered = false
        }
        guard follow.shown else { return }
        while !Task.isCancelled {
            var pause: Duration = .milliseconds(100)
            let started = connection()
            do {
                let update = try await client.sessionsCloudTranscriptFollow(
                    CloudTranscriptFollowParams(after: revision, sessionId: id))
                guard !Task.isCancelled, id == sessionID else { return }
                if started == connection() {
                    revision = update.revision
                    if let page = update.page { timeline.replace(page) }
                    if error != nil { error = nil }
                    if !answered { answered = true }
                }
            } catch {
                guard !Task.isCancelled, id == sessionID else { return }
                guard started == connection() else { continue }
                // Cloud no longer shows it to you: neither does this.
                let refused: [ErrorKind] = [.cloudRefused, .notSignedIn, .notFound]
                if refused.map(\.rawValue).contains((error as? CoreError)?.kind) { timeline.clear() }
                self.error = ChatTimeline.failure(error.localizedDescription)
                pause = retry
                if !answered { answered = true }
            }
            // A busy session is drawn a few times a second, not once per event.
            do { try await Task.sleep(for: pause) } catch { return }
        }
    }
}
