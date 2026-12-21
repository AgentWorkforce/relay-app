import AppKit
import SwiftUI
import RelayDesktopCore

struct LocalSessionCountPreference: PreferenceKey {
    static var defaultValue: Int? = nil
    static func reduce(value: inout Int?, nextValue: () -> Int?) { value = nextValue() ?? value }
}

/// The prototype's table, with generated task threads as its initial view.
/// Existing sharing and deletion routes remain the authority for controls.
struct LocalSessionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.windowIsVisible) private var visible
    var relay: RelayModel
    @Environment(\.uiZoom) private var zoom
    @State private var tableWidth: CGFloat = 0
    @State private var rowOrdinals: [String: Int] = [:]
    @State private var hoveredRow: String?
    @State private var onScreen = false
    @AppStorage("sessions.rowsPerPage") private var rowsPerPage = 10
    @State private var pageIndex = 0
    @State private var display = false
    @State private var selection: Set<String> = []
    @State private var collapsed: Set<String> = []
    @State private var deletion: [String] = []
    @State private var deletionRevision = 0
    @State private var confirmsDeletion = false
    private var allRows: [LocalSessionRow] { model.sessionResults.rows }
    private var pageSize: Int { [10, 25, 50, 100].contains(rowsPerPage) ? rowsPerPage : 10 }
    private var currentPage: Int { min(pageIndex, max(0, (allRows.count - 1) / pageSize)) }
    private var rows: [LocalSessionRow] { Array(allRows.dropFirst(currentPage * pageSize).prefix(pageSize)) }
    private var pageGroups: [SessionTableGroup] { SessionTableGroup.onPage(model.sessionResults.groups, rows: rows) }

    var body: some View {
        let _ = BodyEvaluations.record("LocalSessionsView")
        Group {
            if let row = model.selectedLocalSession {
                LocalTranscriptView(row: row, client: model.client, relay: relay).id(row.id)
            } else {
                table
            }
        }
        .background(CloudTheme.background)
        .preference(key: LocalSessionCountPreference.self, value: rows.count)
        .onAppear { onScreen = true; updateOrdinals(); reportVisibility() }
        .onDisappear { onScreen = false; reportVisibility() }
        .onChange(of: visible) { reportVisibility() }
        .onChange(of: model.selectedLocalSession == nil) { reportVisibility() }
        .onChange(of: model.readIdentity) { selection = []; collapsed = []; deletion = []; confirmsDeletion = false; pageIndex = 0 }
        .onChange(of: rows, initial: true) { _, rows in
            model.skipPanel.recordVisibleSessions(rows.filter { !model.hiddenSessionIDs.contains($0.id) }, owner: model.readIdentity)
        }
        .onChange(of: model.skipPanel.isEnabled) { _, enabled in
            if enabled { model.skipPanel.recordVisibleSessions(rows.filter { !model.hiddenSessionIDs.contains($0.id) }, owner: model.readIdentity) }
        }
        .onChange(of: model.sessionSearch) { pageIndex = 0 }
        .onChange(of: model.sessionGrouping) { pageIndex = 0 }
        .onChange(of: rowsPerPage) { pageIndex = 0 }
        .onChange(of: model.sessionResults.generation) { selection.formIntersection(Set(allRows.map(\.id))); updateOrdinals() }
        .task(id: "\(model.readIdentity)|\(model.isCoreConnected)|\(model.sessionGrouping)") {
            guard model.sessionGrouping == .thread else { return }
            while !Task.isCancelled {
                await model.refreshWorkGroups()
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .alert("Delete cloud copies?", isPresented: $confirmsDeletion) {
            Button("Cancel", role: .cancel) { deletion = [] }
            Button("Delete from Cloud", role: .destructive) {
                let keys = deletion; let revision = deletionRevision; deletion = []
                guard revision == model.uploadConnectionRevision else { return }
                Task { await model.excludeSessions(keys: keys, confirmedAt: revision) }
            }
        } message: {
            Text("The cloud copies are deleted, future uploads stop, and the sessions leave Relay. Local history stays on this computer.")
        }
    }

    private func updateOrdinals() { rowOrdinals = Dictionary(uniqueKeysWithValues: allRows.enumerated().map { ($0.element.id, $0.offset) }) }
    private var presentedColumns: SessionColumnLayout { model.sessionColumns.presented(in: tableWidth) }
    private func columnWidth(_ column: SessionColumn) -> CGFloat {
        presentedColumns.width(for: column) + (column == presentedColumns.expandingColumn ? max(0, tableWidth - presentedColumns.minimumWidth) : 0)
    }
    private func reportVisibility() { model.sessionListVisibilityChanged(onScreen && visible && model.selectedLocalSession == nil) }

    private var table: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                SessionHeaderSearch(relay: relay)
                SavedSessionViewControls()
                SessionFilterMenu()
                Button { display.toggle() } label: { Label("Display", systemImage: "slider.horizontal.3").zoomFont(size: 14, weight: .regular) }
                    .buttonStyle(SessionDisplayButtonStyle())
                    .popover(isPresented: $display) { displayOptions }
            }.zoomPadding(.horizontal, 18).zoomPadding(.top, 24).zoomPadding(.bottom, 16)
            AskOrchestratorBar(scope: "these \(rows.count) sessions", rows: rows)
            if !selection.isEmpty { bulkActions }
            GeometryReader { geometry in
                ScrollView(.horizontal) {
                    VStack(spacing: 0) {
                        header
                        Divider().overlay(CloudTheme.border)
                        ScrollView {
                            sessionRows
                        }
                    }.frame(minWidth: max(geometry.size.width, zoom.scale(presentedColumns.minimumWidth)), alignment: .leading)
                }
                .onChange(of: geometry.size.width, initial: true) { _, width in tableWidth = width / zoom.scale(1) }
                .onChange(of: zoom.factor) { tableWidth = geometry.size.width / zoom.scale(1) }
            }
            if let error = model.sessionsError {
                Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning).zoomPadding(.horizontal, 18)
            }
            pager
        }
    }

    private var pager: some View {
        HStack(spacing: 10) {
            Text("Rows per page").foregroundStyle(CloudTheme.secondary)
            Menu {
                ForEach([10, 25, 50, 100], id: \.self) { size in
                    Button { rowsPerPage = size } label: {
                        if size == pageSize { Label(size.formatted(), systemImage: "checkmark") }
                        else { Text(size.formatted()) }
                    }
                }
            } label: {
                HStack(spacing: 8) { Text(pageSize.formatted()); Image(systemName: "chevron.down").zoomFont(size: 10) }
            }.buttonStyle(SessionDisplayButtonStyle(height: 26)).accessibilityLabel("Rows per page")
            Spacer()
            Text(allRows.isEmpty ? "0 of 0" : "\(currentPage * pageSize + 1)–\(min(allRows.count, (currentPage + 1) * pageSize)) of \(allRows.count)\(model.canLoadMoreSessions ? "+" : "")")
                .monospacedDigit()
            Button { pageIndex = max(0, currentPage - 1) } label: { Image(systemName: "chevron.left") }
                .disabled(currentPage == 0).accessibilityLabel("Previous page")
            Button {
                if (currentPage + 1) * pageSize < allRows.count { pageIndex = currentPage + 1 }
                else { Task { let next = currentPage + 1; await model.loadMoreSessions(); pageIndex = next } }
            } label: {
                if model.isLoadingSessions { ProgressView().controlSize(.mini) }
                else { Image(systemName: "chevron.right") }
            }.disabled(model.isLoadingSessions || ((currentPage + 1) * pageSize >= allRows.count && !model.canLoadMoreSessions))
                .accessibilityLabel("Next page")
        }.buttonStyle(CloudControlStyle(flat: true, height: 26, horizontalPadding: 6))
            .zoomFont(size: 13, weight: .regular).zoomPadding(.horizontal, 18).zoomFrame(height: 48)
            .overlay(alignment: .top) { Rectangle().fill(CloudTheme.border).frame(height: 1) }
    }

    private var displayOptions: some View { SessionDisplayOptions(availableWidth: tableWidth) }

    private var header: some View {
        HStack(spacing: 12) {
            Toggle("Select all", isOn: Binding(get: { !rows.isEmpty && selection == Set(rows.map(\.id)) }, set: { selection = $0 ? Set(rows.map(\.id)) : [] }))
                .labelsHidden().toggleStyle(SessionTableCheckboxStyle()).zoomFrame(width: 28, alignment: .leading)
            ForEach(presentedColumns.visible) { column in
                Button {
                    if let sort = column.sortColumn { model.sessionSort.select(sort) }
                } label: {
                    HStack(spacing: 5) {
                        if column != .upload || !presentedColumns.hidesUploadLabel {
                            Text(column.title).fixedSize(horizontal: true, vertical: false)
                        }
                        if column == .session { Text(allRows.count.formatted()).foregroundStyle(CloudTheme.secondary) }
                        if let sort = column.sortColumn, model.sessionSort.column == sort, column != .upload || !presentedColumns.hidesUploadLabel {
                            Image(systemName: model.sessionSort.ascending ? "arrow.up" : "arrow.down").zoomFont(size: 10)
                        }
                        Spacer(minLength: 0)
                    }
                }.accessibilityLabel(column.title)
                .foregroundStyle(column.sortColumn == model.sessionSort.column ? CloudTheme.foreground : CloudTheme.placeholder)
                .buttonStyle(.plain).disabled(column.sortColumn == nil)
                    .help(column.sortColumn == nil ? "Machine sorting is not available for local sessions." : "Sort by \(column.title.lowercased())")
                    .zoomFrame(width: columnWidth(column), alignment: .leading)
            }
        }.zoomFont(size: 12, weight: .regular).foregroundStyle(CloudTheme.placeholder)
            .zoomPadding(.horizontal, 18).zoomFrame(height: 32)
    }

    // Keep the rows directly inside the scroll view's lazy stack. A single
    // eager stack inside a timeline laid out the entire page on every tick.
    @ViewBuilder private var sessionRows: some View {
        if model.sessionGrouping == .thread, let read = model.workGroupTopics, !read.isEmpty {
            TimelineView(.periodic(from: .now, by: 30)) { clock in
                LazyVStack(spacing: 0) {
                    threads(read, at: clock.date)
                    emptyState
                }
            }
        } else {
            LazyVStack(spacing: 0) {
                if model.sessionGrouping == .thread {
                    Text("Task grouping is not available yet. Your sessions are listed below.")
                        .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(16)
                    ForEach(rows) { row in tableRow(row) }
                } else {
                    ForEach(pageGroups) { group in
                        if model.sessionGrouping != .none { groupHeading(group.id, title: group.key, count: group.rows.count) }
                        if !collapsed.contains(group.id) { ForEach(group.rows) { row in tableRow(row) } }
                    }
                }
                emptyState
            }
        }
    }

    @ViewBuilder private var emptyState: some View {
        if rows.isEmpty {
            if model.isLoadingSessions {
                Text("Reading sessions…").zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).zoomPadding(40)
            } else if model.sessionSearch.trimmingCharacters(in: .whitespaces).isEmpty {
                SessionsEmptyState(title: WorkspaceSidebarCopy.noSessions, detail: WorkspaceSidebarCopy.noSessionsDetail)
            } else {
                SessionsEmptyState(symbol: "magnifyingglass", title: WorkspaceSidebarCopy.noMatches) {
                    Button(WorkspaceSidebarCopy.clearSearch) { model.sessionSearch = "" }
                        .buttonStyle(CloudControlStyle(flat: false, height: 28))
                }
            }
        }
    }

    @ViewBuilder private func threads(_ read: [WorkGroupTopic], at now: Date) -> some View {
        let topics = read.filter { $0.expiresAt.map { now < $0 } ?? true }.map { $0.refreshed(at: now) }
        if topics.isEmpty { Text(WorkGroupsCopy.empty).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(16) }
        let grouped = Set(topics.flatMap { $0.outline.map { "\($0.node.session.source):\($0.node.session.sessionId)" } })
        ForEach(topics) { topic in
            let members = rows.filter { row in topic.outline.contains { $0.node.session.source == row.source && $0.node.session.sessionId == row.sessionID } }
            if !members.isEmpty || model.sessionSearch.isEmpty || topic.matches(model.sessionSearch) {
                groupHeading(topic.id, title: topic.label, summary: topic.generatedSummary, count: topic.memberCount)
                if !collapsed.contains(topic.id) {
                    ForEach(topic.outline) { node in
                        if let row = members.first(where: { $0.source == node.node.session.source && $0.sessionID == node.node.session.sessionId }) {
                            tableRow(row, depth: node.depth)
                        } else if !model.localSessionRows.contains(where: { $0.source == node.node.session.source && $0.sessionID == node.node.session.sessionId }) && !model.hiddenSessionIDs.contains("\(node.node.session.source):\(node.node.session.sessionId)") {
                            HStack(spacing: 6) {
                                SessionTableBadge(source: node.node.session.source)
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(node.node.name).zoomFont(size: 14, weight: .medium).foregroundStyle(CloudTheme.foreground)
                                    Text("Not on this computer").zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                                }
                                Spacer(minLength: 0)
                            }.zoomPadding(.leading, 58 + CGFloat(min(node.depth, 6) * 14)).zoomPadding(.trailing, 18).zoomFrame(height: 56)
                        }
                    }
                }
            }
        }
        ungrouped(rows.filter { !grouped.contains("\($0.source):\($0.sessionID)") })
    }

    @ViewBuilder private func ungrouped(_ rows: [LocalSessionRow]) -> some View {
        if !rows.isEmpty {
            groupHeading("ungrouped", title: "Other sessions", count: rows.count)
            if !collapsed.contains("ungrouped") { ForEach(rows) { row in tableRow(row) } }
        }
    }

    private func groupHeading(_ id: String, title: String, summary: String = "", count: Int) -> some View {
        Button { if !collapsed.insert(id).inserted { collapsed.remove(id) } } label: {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: collapsed.contains(id) ? "chevron.right" : "chevron.down").zoomFont(size: 10)
                VStack(alignment: .leading, spacing: 5) {
                    HStack { Text(title).zoomFont(size: 13, weight: .medium); Text(count.formatted()).foregroundStyle(CloudTheme.secondary) }
                    if !summary.isEmpty { Text(summary).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(3) }
                }
                Spacer()
            }.frame(maxWidth: .infinity, alignment: .leading).zoomPadding(.horizontal, 24).zoomPadding(.vertical, 14)
        }.buttonStyle(.plain).background(CloudTheme.card).accessibilityValue(collapsed.contains(id) ? "Collapsed" : "Expanded")
    }

    private func tableRow(_ row: LocalSessionRow, depth: Int = 0) -> some View {
        HStack(spacing: 12) {
            Toggle("Select \(row.title)", isOn: Binding(get: { selection.contains(row.id) }, set: { if $0 { selection.insert(row.id) } else { selection.remove(row.id) } }))
                .labelsHidden().toggleStyle(SessionTableCheckboxStyle()).zoomFrame(width: 28, alignment: .leading)
            ForEach(presentedColumns.visible) { column in
                cell(column, row: row, depth: depth).zoomFrame(width: columnWidth(column), alignment: .leading)
            }
        }.zoomFont(size: 13, weight: .regular).foregroundStyle(CloudTheme.secondary)
            .zoomPadding(.horizontal, 18).zoomFrame(height: 56)
            .background(selection.contains(row.id) || hoveredRow == row.id ? CloudTheme.tableHover : ((rowOrdinals[row.id] ?? 0).isMultiple(of: 2) ? CloudTheme.background : CloudTheme.tableStripe))
            .onHover { hoveredRow = $0 ? row.id : (hoveredRow == row.id ? nil : hoveredRow) }
            .contentShape(Rectangle()).contextMenu {
                Button("Open session") { model.selectedLocalSession = row }
                Button(model.hiddenSessionIDs.contains(row.id) ? "Unhide" : "Hide") { Task { await model.setSessionsHidden(keys: [row.id], hidden: !model.hiddenSessionIDs.contains(row.id)) } }
            }
    }

    @ViewBuilder private func cell(_ column: SessionColumn, row: LocalSessionRow, depth: Int) -> some View {
        switch column {
        case .session:
            Button { model.selectedLocalSession = row } label: {
                HStack(spacing: 6) {
                    SessionTableBadge(source: row.iconSource)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(row.title).zoomFont(size: 14, weight: .medium).foregroundStyle(CloudTheme.foreground).lineLimit(1)
                        if model.hiddenSessionIDs.contains(row.id) { Text("Hidden").zoomFont(size: 11).foregroundStyle(CloudTheme.secondary) }
                        Text([(row.relay?.registration?.name).map { "@" + $0 } ?? AgentIconView.name(for: row.source), row.project].filter { !$0.isEmpty }.joined(separator: " · "))
                            .zoomFont(size: 13, weight: .regular).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                }.zoomPadding(.leading, CGFloat(min(depth, 6) * 14)).frame(maxWidth: .infinity, alignment: .leading)
            }.buttonStyle(.plain)
            if model.hiddenSessionIDs.contains(row.id) {
                Button("Unhide") { Task { await model.setSessionsHidden(keys: [row.id], hidden: false) } }.buttonStyle(CloudControlStyle(flat: true))
            }
        case .machine: Text(AppModel.computerName).lineLimit(1).truncationMode(.tail)
        case .status: SessionTableActivity(status: model.sessionSearchSource.snapshot(model: model, relay: relay).metadata[row.id]?.status ?? "Unknown")
        case .project: Text(row.project.isEmpty ? "—" : row.project).lineLimit(1)
        case .updated: Text(WorkTopic.age(of: row.updatedAt))
        case .created: Text(WorkTopic.age(of: row.createdAt))
        case .harness: Text(AgentIconView.name(for: row.source))
        case .model: Text(row.modelName).lineLimit(1)
        case .reasoning: Text(row.reasoning)
        case .directory: Text(row.directory).lineLimit(1).truncationMode(.middle).help(row.directory)
        case .sessionID: Text(row.sessionID).lineLimit(1).textSelection(.enabled)
        case .relay:
            if let session = row.relay {
                let presence = relay.presence(of: session)
                Toggle("Messages for \(row.title)", isOn: Binding(get: { presence.isOn }, set: { relay.requestRelay($0, for: session) }))
                    .labelsHidden().toggleStyle(SessionTableSwitchStyle()).disabled(!relay.canToggle(session, presence: presence) || model.hiddenSessionIDs.contains(row.id))
                    .help(relay.switchHelp(session, presence: presence))
            } else {
                Toggle("Messages for \(row.title)", isOn: .constant(false)).labelsHidden().toggleStyle(SessionTableSwitchStyle())
                    .disabled(true).opacity(0.4).help("Messages are not available for this session.")
            }
        case .upload:
            if let upload = row.upload {
                let state = model.uploadState(for: upload)
                let stopping = model.stoppingUploads.contains(row.id)
                let title = stopping ? "Deleting…" : state.label(for: upload)
                let detail = stopping ? "Deleting the cloud copy and stopping future uploads" : state.detail
                HStack(spacing: 6) {
                    SessionStatusCell(state: state, stopping: stopping, table: true, tableLabel: title)
                    if !presentedColumns.hidesUploadLabel {
                        Text(title.replacingOccurrences(of: "Uploads in", with: "In").replacingOccurrences(of: "Uploading…", with: "Uploading")).lineLimit(1).foregroundStyle(CloudTheme.secondary)
                    }
                }.help(title + "\n" + detail)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("Upload for \(row.title): \(title)")
                    .accessibilityValue(detail)
            } else if presentedColumns.hidesUploadLabel {
                Image(systemName: "clock").foregroundStyle(CloudTheme.secondary).help("Indexing").accessibilityLabel("Upload for \(row.title): Indexing")
            } else { Text("Indexing").foregroundStyle(CloudTheme.secondary).help("Indexing").accessibilityLabel("Upload for \(row.title): Indexing") }
        }
    }

    private var bulkActions: some View {
        HStack(spacing: 12) {
            Text("\(selection.count) selected")
            Button("Receive messages") { for row in allRows where selection.contains(row.id) && !model.hiddenSessionIDs.contains(row.id) { if let session = row.relay, relay.canToggle(session, presence: relay.presence(of: session)) { relay.requestRelay(true, for: session) } } }
            Button("Upload") { Task { await model.includeSessions(keys: Array(selection)) } }
            Button("Hide") { let keys = Array(selection); selection = []; Task { await model.setSessionsHidden(keys: keys, hidden: true) } }
            if model.canDeleteFromCloud {
                Button("Delete cloud copies", role: .destructive) { deletion = Array(selection); deletionRevision = model.uploadConnectionRevision; confirmsDeletion = true }
            }
            Spacer()
            Button("Clear") { selection = [] }
        }.buttonStyle(CloudControlStyle(flat: true)).zoomFont(size: 12).zoomPadding(.horizontal, 24).zoomPadding(.vertical, 8).background(CloudTheme.card)
    }
}

/// Sessions' empty table: centred title, a line under it, and an action.
private struct SessionsEmptyState<Action: View>: View {
    var symbol: String?
    let title: String
    var detail: String?
    @ViewBuilder var action: Action

    var body: some View {
        VStack(spacing: 8) {
            if let symbol {
                Image(systemName: symbol).zoomFont(size: 20).foregroundStyle(CloudTheme.placeholder)
            }
            Text(title).zoomFont(size: 14, weight: .medium).foregroundStyle(CloudTheme.foreground)
            if let detail {
                Text(detail).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                    .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
            }
            action.zoomPadding(.top, 4)
        }
        .zoomFrame(maxWidth: 360)
        .frame(maxWidth: .infinity)
        .zoomPadding(.vertical, 48)
    }
}

private extension SessionsEmptyState where Action == EmptyView {
    init(symbol: String? = nil, title: String, detail: String? = nil) {
        self.init(symbol: symbol, title: title, detail: detail) { EmptyView() }
    }
}
