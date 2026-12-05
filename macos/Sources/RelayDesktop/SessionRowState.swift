import Foundation
import RelayDesktopCore

/// Lookups for a session row's activity status, made once per model change
/// instead of scanning the session lists for every row.
@MainActor
struct SessionRowIndex {
    private let lookup: SessionRowLookup

    init(model: AppModel, relay: RelayModel, lookup: SessionRowLookup? = nil) {
        self.lookup = lookup ?? SessionRowLookup(model: model, relay: relay)
    }

    func relaySession(for row: LocalSessionRow) -> LocalSession? {
        guard let original = row.relay else { return nil }
        return lookup.relaySessions[original.id] ?? original
    }

    func activityStatus(for row: LocalSessionRow) -> String {
        let session = relaySession(for: row)
        if lookup.archivedUploadKeys.contains(row.id) || session.map({ lookup.archivedTargets.contains($0.target) }) == true { return "Archived" }
        guard let session, session.running != false else { return "Finished" }
        if let name = session.registration?.name, lookup.idleNames.contains(name) { return "Idle" }
        return session.isActive(nowMs: lookup.nowMs) ? "Active" : "Idle"
    }
}

/// Immutable dictionaries can be shared by render passes without retaining the models.
@MainActor
struct SessionRowLookup {
    let relaySessions: [String: LocalSession]
    let archivedUploadKeys: Set<String>
    let archivedTargets: Set<Target>
    let idleNames: Set<String>
    /// When Status judges a Devin Cloud session's activity. The lookup is
    /// rebuilt whenever activity changes (`RelayModel.armActivityCheck`).
    let nowMs = currentTimeMs()

    init(model: AppModel, relay: RelayModel) {
        relaySessions = Dictionary(relay.sessions.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        archivedUploadKeys = model.queryArchivedSessionKeys ?? Set(relay.archivedAgents.compactMap(\.target.uploadKey))
        archivedTargets = model.queryArchivedSessionKeys == nil ? Set(relay.archivedAgents.map(\.target)) : []
        idleNames = Set(relay.roster.filter { $0.liveness == .idle }.map(\.name))
    }

}
