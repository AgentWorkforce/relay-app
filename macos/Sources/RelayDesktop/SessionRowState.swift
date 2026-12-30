import Foundation
import RelayDesktopCore

/// Everything one Sessions table row draws, as plain values. Rows compare
/// these instead of observing the models, so a model change redraws only the
/// rows whose own values changed.
struct SessionRowState: Equatable {
    /// The projected row: title, project, dates and the other sortable fields.
    let row: LocalSessionRow
    /// The latest confirmed copies. Search results are projected
    /// asynchronously; controls read these so clearing optimistic intent
    /// cannot flash old values.
    let upload: UploadSession?
    let relaySession: LocalSession?
    let uploadState: SessionUploadState
    let stopping: Bool
    let hidden: Bool
    let hiding: Bool
    let error: String?
    /// What the Status column says and the state the row leads with: the
    /// core's reading of the session.
    let status: SessionStatus
    let presence: RelayPresence
    let canToggleRelay: Bool
    /// Why an off switch cannot turn on while the session is not seen
    /// running; the switch stays pressable to say so.
    let notRunningReason: String?
    let title: String
    var attention: SessionAttention { status.attention }
    var statusLabel: String { status.label }
    /// Skip's reason for the session's state, when it has one; otherwise
    /// what its harness says it is doing right now.
    var summary: String? = nil
    var workGroup: String? = nil
    /// Skip's reading of the work. Derived, and shown as its own fact: it
    /// never decides the status.
    var workState: SkipWorkState? = nil

    var host: String? { relaySession?.host ?? upload?.host }
}

/// Lookups for building row states, made once per model change instead of
/// scanning the session lists for every row.
@MainActor
struct SessionRowIndex {
    private let model: AppModel
    private let relay: RelayModel
    private let lookup: SessionRowLookup

    init(model: AppModel, relay: RelayModel, lookup: SessionRowLookup? = nil) {
        self.model = model
        self.relay = relay
        self.lookup = lookup ?? SessionRowLookup(model: model, relay: relay)
    }

    func relaySession(for row: LocalSessionRow) -> LocalSession? {
        guard let original = row.relay else { return nil }
        return lookup.relaySessions[original.id] ?? original
    }

    /// Whether the thread is archived: in its harness, or in Agent Relay.
    func isArchived(_ row: LocalSessionRow) -> Bool {
        let session = relaySession(for: row)
        if lookup.archivedUploadKeys.contains(row.id) || session.map({ lookup.archivedTargets.contains($0.target) }) == true { return true }
        return live(for: row)?.archived == true
    }

    /// The core's reading of the row's session: the one it gives a session
    /// it lists as running here, else the one it gives the row's history
    /// key. No reading is a session that has ended.
    func live(for row: LocalSessionRow) -> SessionLive? {
        relaySession(for: row).flatMap { lookup.live[$0.target] } ?? lookup.liveByKey[row.id]
    }

    func status(for row: LocalSessionRow) -> SessionStatus {
        SessionStatus(reading: live(for: row), archived: isArchived(row), known: lookup.liveKnown)
    }

    func state(for row: LocalSessionRow) -> SessionRowState {
        let upload = lookup.uploads[row.id] ?? row.upload
        let session = relaySession(for: row)
        let hidden = model.hiddenSessionIDs.contains(row.id)
        let presence = session.map { relay.presence(of: $0) } ?? .off
        let work = model.sessionWork.work(for: row.id)
        let status = status(for: row)
        // A thread that is archived or has ended is doing nothing now.
        let live = status.attention == .finished ? nil : live(for: row)
        return SessionRowState(
            row: row, upload: upload, relaySession: session,
            uploadState: upload.map { model.uploadState(for: $0) } ?? .discovering,
            stopping: upload.map { model.stoppingUploads.contains($0.id) } ?? false,
            hidden: hidden, hiding: model.hidingSessionIDs.contains(row.id),
            error: model.uploadErrors[row.id] ?? session.flatMap { relay.relayError(for: $0) },
            status: status,
            presence: presence,
            canToggleRelay: session.map { !hidden && relay.canToggle($0, presence: presence) } ?? false,
            notRunningReason: session.flatMap { hidden ? nil : relay.notRunningReason($0, presence: presence) },
            title: relay.displayedTitle(for: row.withLatestSources(upload: upload, relay: session)),
            // A prompt waiting now is newer than Skip's reason for an older state.
            summary: (live?.state == .waitingForYou ? live?.line : nil)
                ?? work.flatMap { $0.reason.isEmpty ? nil : $0.reason } ?? live?.line,
            workGroup: work?.group,
            workState: work?.state)
    }
}

/// Immutable dictionaries can be shared by render passes without retaining the models.
@MainActor
struct SessionRowLookup {
    let uploads: [String: UploadSession]
    let relaySessions: [String: LocalSession]
    let archivedUploadKeys: Set<String>
    let archivedTargets: Set<Target>
    let live: [Target: SessionLive]
    let liveByKey: [String: SessionLive]
    /// Whether the core's readings have arrived.
    let liveKnown: Bool
    /// When Status judges a Devin Cloud session's activity. The lookup is
    /// rebuilt whenever activity changes (`RelayModel.armActivityCheck`).
    let nowMs = currentTimeMs()

    init(model: AppModel, relay: RelayModel) {
        uploads = Dictionary(model.sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        relaySessions = Dictionary(relay.sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        archivedUploadKeys = model.queryArchivedSessionKeys ?? Set(relay.archivedAgents.compactMap(\.target.uploadKey))
        archivedTargets = model.queryArchivedSessionKeys == nil ? Set(relay.archivedAgents.map(\.target)) : []
        live = model.sessionLive
        liveByKey = model.sessionLiveByKey
        liveKnown = model.sessionLiveKnown
    }

}
