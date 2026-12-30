import Foundation
import RelayDesktopCore

/// Immutable search input shared by query projections. Building metadata and
/// suggestions belongs to source updates, not to each settled keystroke.
struct SessionSearchSource {
    let entries: [SessionSearchSnapshot.Entry]
    let metadata: [String: SessionSearchSnapshot.Entry]
    let rows: [LocalSessionRow]
    let harnessNames: [String: String]
    /// When the entries' statuses were judged; searches over them judge
    /// `is:active` at the same time, so a row's Status and its match agree.
    let nowMs: Int64

    init(entries: [SessionSearchSnapshot.Entry], harnessNames: [String: String], nowMs: Int64 = currentTimeMs()) {
        self.entries = entries
        metadata = Dictionary(entries.map { ($0.row.id, $0) }, uniquingKeysWith: { _, last in last })
        rows = entries.map(\.row)
        self.harnessNames = harnessNames
        self.nowMs = nowMs
    }
}

@MainActor
final class SessionSearchSourceCache {
    struct Rows {
        let values: [LocalSessionRow]
        let harnesses: [String]
        let projects: [String]
        let harnessNames: [String: String]
    }
    private struct RowsKey: Equatable {
        let relay: ObjectIdentifier
        let uploads: UInt64
        let sessions: UInt64
    }
    private struct MetadataKey: Equatable {
        let rows: RowsKey
        let upload: UInt64
        let relay: UInt64
    }
    private var rowsKey: RowsKey?
    private var metadataKey: MetadataKey?
    private var cachedRows: Rows?
    private var cachedSource: SessionSearchSource?
    private var cachedLookup: SessionRowLookup?
    private(set) var rowsBuildCount = 0
    private(set) var metadataBuildCount = 0

    func rows(model: AppModel, relay: RelayModel) -> Rows {
        let key = RowsKey(relay: ObjectIdentifier(relay), uploads: model.sessionRowsRevision, sessions: relay.sessionRowsRevision)
        if rowsKey != key {
            let values = LocalSessionRow.mergeUnsorted(uploads: model.sessions, sessions: model.queriedLocalSessions ?? relay.sessions)
                .map { $0.withTitle(relay.titleEdits.title(for: $0.id)) }
            let paged = model.client.offers(CoreMethod.uploaderSessionsQuery)
            let harnesses = model.sessionFacets?.harnesses ?? (paged ? [] : Set(values.map(\.source)).sorted())
            cachedRows = Rows(values: values, harnesses: harnesses,
                projects: model.sessionFacets?.projects ?? (paged ? [] : Set(values.map(\.project).filter { !$0.isEmpty }).sorted()),
                harnessNames: Dictionary(uniqueKeysWithValues: Set(values.map(\.source)).union(harnesses).map { ($0, AgentIconView.name(for: $0)) }))
            rowsKey = key
            rowsBuildCount += 1
        }
        return cachedRows!
    }

    func snapshot(model: AppModel, relay: RelayModel) -> SessionSearchSource {
        let rows = rows(model: model, relay: relay)
        let key = MetadataKey(rows: rowsKey!, upload: model.sessionSearchMetadataRevision, relay: relay.sessionSearchMetadataRevision)
        if metadataKey != key {
            let lookup = SessionRowLookup(model: model, relay: relay)
            let index = SessionRowIndex(model: model, relay: relay, lookup: lookup)
            let work = model.sessionWork
            let entries = rows.values.map { row in
                let status = index.status(for: row)
                let known = work.work(for: row.id)
                return SessionSearchSnapshot.Entry(row: row,
                    uploadState: row.upload.map { model.uploadState(for: $0) } ?? .discovering,
                    status: status.label,
                    onRelay: row.relay.map { relay.presence(of: $0).isOn },
                    uploadEnabled: row.upload.map { !model.stoppingUploads.contains($0.id) && ($0.included || model.requestingUploads.contains($0.id)) },
                    attention: status.attention,
                    workGroup: known?.group)
            }
            cachedSource = SessionSearchSource(entries: entries, harnessNames: rows.harnessNames, nowMs: lookup.nowMs)
            cachedLookup = lookup
            metadataKey = key
            metadataBuildCount += 1
        }
        return cachedSource!
    }

    func rowIndex(model: AppModel, relay: RelayModel) -> SessionRowIndex {
        _ = snapshot(model: model, relay: relay)
        return SessionRowIndex(model: model, relay: relay, lookup: cachedLookup!)
    }
}
