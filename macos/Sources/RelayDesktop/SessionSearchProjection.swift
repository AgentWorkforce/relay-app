import Foundation
import Observation
import RelayDesktopCore

struct SessionSearchSnapshot {
    struct Entry {
        let row: LocalSessionRow
        let uploadState: SessionUploadState?
        let status: String?
        let onRelay: Bool?
        let uploadEnabled: Bool?
        var attention: SessionAttention? = nil
        var workGroup: String? = nil
    }
    let entries: [Entry]
    let metadata: [String: Entry]
    let sourceRows: [LocalSessionRow]
    let query: String
    let sort: LocalSessionSort
    var grouping: LocalSessionGrouping = .none
    var harnessNames: [String: String] = [:]
    var hiddenSessionIDs: Set<String> = []
    var showHiddenSessions = false
    var showFinishedSessions = true
    var groupSummaries: [String: String] = [:]
    /// When the source's statuses were judged.
    var nowMs: Int64 = currentTimeMs()

    init(entries: [Entry], query: String, sort: LocalSessionSort, grouping: LocalSessionGrouping = .none,
         harnessNames: [String: String] = [:], hiddenSessionIDs: Set<String> = [], showHiddenSessions: Bool = false) {
        self.init(source: SessionSearchSource(entries: entries, harnessNames: harnessNames), query: query,
                  sort: sort, grouping: grouping, hiddenSessionIDs: hiddenSessionIDs, showHiddenSessions: showHiddenSessions)
    }

    init(source: SessionSearchSource, query: String, sort: LocalSessionSort, grouping: LocalSessionGrouping = .none,
         hiddenSessionIDs: Set<String> = [], showHiddenSessions: Bool = false) {
        entries = source.entries
        metadata = source.metadata
        sourceRows = source.rows
        harnessNames = source.harnessNames
        nowMs = source.nowMs
        self.query = query
        self.sort = sort
        self.grouping = grouping
        self.hiddenSessionIDs = hiddenSessionIDs
        self.showHiddenSessions = showHiddenSessions
    }

    struct Result {
        let rows: [LocalSessionRow]
        let groups: [SessionTableGroup]
    }

    func results() -> Result {
        var parsed = LocalSessionQuery(query)
        parsed.nowMs = nowMs
        let filtered = entries.filter { !Task.isCancelled && (showHiddenSessions || !hiddenSessionIDs.contains($0.row.id)) && (showFinishedSessions || $0.attention != .finished)
            && parsed.matches($0.row, uploadState: $0.uploadState, active: $0.attention?.isActive) }.map(\.row)
        let rows = sort.sorted(filtered, status: { metadata[$0.id]?.status },
                           onRelay: { metadata[$0.id]?.onRelay }, uploadEnabled: { metadata[$0.id]?.uploadEnabled },
                           attention: { metadata[$0.id]?.attention })
        var keys: [String] = []
        var grouped: [String: [LocalSessionRow]] = [:]
        for row in rows {
            if Task.isCancelled { break }
            let key: String
            switch grouping {
            // Ordered by attention, an ungrouped list is sectioned by state.
            case .none: key = sort.column == .attention ? (metadata[row.id]?.attention ?? .idle).title : ""
            case .workGroup: key = metadata[row.id]?.workGroup ?? SessionWorkIndex.ungrouped
            case .harness: key = harnessNames[row.source] ?? row.source
            case .project: key = row.project.isEmpty ? "No project" : row.project
            case .status: key = metadata[row.id]?.uploadState?.title ?? SessionUploadState.discovering.title
            case .week: key = LocalSessionGrouping.week(row.updatedAt)
            }
            if grouped[key] == nil { keys.append(key) }
            grouped[key, default: []].append(row)
        }
        // Sessions no work group claims come last, whatever the order.
        if grouping == .workGroup, let index = keys.firstIndex(of: SessionWorkIndex.ungrouped) {
            keys.append(keys.remove(at: index))
        }
        return Result(rows: rows, groups: keys.map { key in
            var counts: [SessionAttention: Int] = [:]
            for row in grouped[key]! { if let state = metadata[row.id]?.attention { counts[state, default: 0] += 1 } }
            return SessionTableGroup(key: key, rows: grouped[key]!, attention: counts,
                                     summary: grouping == .workGroup ? groupSummaries[key] : nil)
        })
    }
}

/// One group of the Sessions table. Row identities are resolved here, off the
/// main thread, so scrolling never recomputes them for every row.
struct SessionTableGroup: Identifiable {
    struct Item: Identifiable {
        let id: String
        let row: LocalSessionRow
        let striped: Bool
    }
    let key: String
    let rows: [LocalSessionRow]
    let items: [Item]
    /// How many of the group's sessions are in each state, for its header.
    let attention: [SessionAttention: Int]
    /// Skip's line about a work group.
    let summary: String?
    var id: String { key }

    init(key: String, rows: [LocalSessionRow], attention: [SessionAttention: Int] = [:], summary: String? = nil) {
        self.key = key
        self.rows = rows
        self.attention = attention
        self.summary = summary
        items = rows.enumerated().map { Item(id: $1.id, row: $1, striped: $0.isMultiple(of: 2)) }
    }
}

/// Keep query editing independent of result computation. Only the latest edit commits.
@MainActor
@Observable
final class SessionSearchProjection {
    private(set) var sourceRows: [LocalSessionRow] = []
    private(set) var rows: [LocalSessionRow] = []
    private(set) var groups: [SessionTableGroup] = []
    private(set) var generation = 0
    @ObservationIgnored private(set) var isPending = true
    private(set) var appliedGrouping: LocalSessionGrouping = .none
    @ObservationIgnored nonisolated(unsafe) private var task: Task<Void, Never>?
    @ObservationIgnored nonisolated(unsafe) private var worker: Task<SessionSearchSnapshot.Result, Never>?
    @ObservationIgnored private var revision = 0

    func schedule(delay: UInt64 = 80_000_000, snapshot: @escaping @MainActor () -> SessionSearchSnapshot) {
        task?.cancel()
        worker?.cancel()
        revision += 1
        isPending = true
        let requestedRevision = revision
        task = Task { [weak self] in
            do { if delay > 0 { try await Task.sleep(nanoseconds: delay) } }
            catch { return }
            guard let self, !Task.isCancelled else { return }
            let input = snapshot()
            if self.sourceRows != input.sourceRows { self.sourceRows = input.sourceRows }
            let computation = Task.detached(priority: .userInitiated) { input.results() }
            self.worker = computation
            let results = await computation.value
            guard !Task.isCancelled, self.revision == requestedRevision else { return }
            self.isPending = false
            if self.appliedGrouping != input.grouping { self.appliedGrouping = input.grouping }
            self.rows = results.rows
            self.groups = results.groups
            self.generation += 1
        }
    }

    func cancel() { task?.cancel(); worker?.cancel(); revision += 1; isPending = false }
    func waitUntilSettled() async { await task?.value }
    deinit { task?.cancel(); worker?.cancel() }
}
