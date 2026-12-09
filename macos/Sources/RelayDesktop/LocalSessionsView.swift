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
    @State private var onScreen = false
    @State private var display = false
    @State private var selection: Set<String> = []
    @State private var collapsed: Set<String> = []
    @State private var deletion: [String] = []
    @State private var deletionRevision = 0
    @State private var confirmsDeletion = false
    private var rows: [LocalSessionRow] { model.sessionResults.rows }

    var body: some View {
        Group {
            if let row = model.selectedLocalSession {
                LocalTranscriptView(row: row, client: model.client, relay: relay).id(row.id)
            } else {
                table
            }
        }
        .background(CloudTheme.background)
        .preference(key: LocalSessionCountPreference.self, value: rows.count)
        .onAppear { onScreen = true; reportVisibility() }
        .onDisappear { onScreen = false; reportVisibility() }
        .onChange(of: visible) { reportVisibility() }
        .onChange(of: model.selectedLocalSession == nil) { reportVisibility() }
        .onChange(of: model.readIdentity) { selection = []; collapsed = []; deletion = []; confirmsDeletion = false }
        .onChange(of: model.sessionResults.generation) { selection.formIntersection(Set(rows.map(\.id))) }
        .task(id: "\(model.readIdentity)|\(model.isCoreConnected)|\(model.sessionGrouping)") {
            guard model.sessionGrouping == .thread else { return }
            while !Task.isCancelled {
                await model.refreshWorkGroups()
                if model.projects == nil { await model.refreshProjects() }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        .alert("Delete cloud copies?", isPresented: $confirmsDeletion) {
            Button("Cancel", role: .cancel) { deletion = [] }
            Button("Delete from Cloud", role: .destructive) {
                let keys = deletion; deletion = []
                guard deletionRevision == model.uploadConnectionRevision else { return }
                Task { await model.excludeSessions(keys: keys, confirmedAt: deletionRevision) }
            }
        } message: {
            Text("The cloud copies are deleted, future uploads stop, and the sessions leave Relay. Local history stays on this computer.")
        }
    }

    private func reportVisibility() { model.sessionListVisibilityChanged(onScreen && visible && model.selectedLocalSession == nil) }

    private var table: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                SessionHeaderSearch(relay: relay)
                SavedSessionViewControls()
                Button { display.toggle() } label: { Label("Display", systemImage: "slider.horizontal.3") }
                    .buttonStyle(CloudControlStyle(height: 32))
                    .popover(isPresented: $display) { displayOptions }
            }.zoomPadding(.horizontal, 24).zoomPadding(.vertical, 12)
            AskOrchestratorBar(scope: "these \(rows.count) sessions")
            if !selection.isEmpty { bulkActions }
            GeometryReader { geometry in
                ScrollView(.horizontal) {
                    VStack(spacing: 0) {
                        header
                        Divider().overlay(CloudTheme.border)
                        ScrollView {
                            LazyVStack(spacing: 0) {
                                if model.sessionGrouping == .thread { threads }
                                else {
                                    ForEach(model.sessionResults.groups) { group in
                                        if model.sessionGrouping != .none { groupHeading(group.id, title: group.key, count: group.rows.count) }
                                        if !collapsed.contains(group.id) { ForEach(group.rows) { row in tableRow(row) } }
                                    }
                                }
                                if rows.isEmpty {
                                    Text(model.isLoadingSessions ? "Reading sessions…" : "No sessions match these filters.")
                                        .zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).zoomPadding(40)
                                }
                            }
                        }
                    }.frame(minWidth: max(geometry.size.width, model.sessionColumns.minimumWidth))
                }
            }
            HStack(spacing: 12) {
                Text("\(rows.count.formatted()) sessions").foregroundStyle(CloudTheme.secondary)
                Spacer()
                if model.canLoadMoreSessions {
                    Button(model.isLoadingSessions ? "Reading…" : "Load older sessions") { Task { await model.loadMoreSessions() } }
                        .buttonStyle(CloudControlStyle(flat: true)).disabled(model.isLoadingSessions)
                }
            }.zoomFont(size: 12).zoomPadding(.horizontal, 24).zoomFrame(height: 44)
        }
    }

    private var displayOptions: some View {
        @Bindable var model = model
        return VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Grouping"); Spacer()
                Picker("Grouping", selection: $model.sessionGrouping) {
                    ForEach([LocalSessionGrouping.thread, .none, .harness, .project, .status, .machine, .week]) { Text($0.title).tag($0) }
                }.labelsHidden()
            }
            Toggle("Show hidden sessions", isOn: $model.showHiddenSessions).toggleStyle(.switch)
            Divider()
            Text("Columns").foregroundStyle(CloudTheme.secondary)
            ForEach(SessionColumn.allCases.filter { ![.session, .status, .updated, .relay, .upload].contains($0) }) { column in
                Toggle(column.title, isOn: Binding(get: { model.sessionColumns.visible.contains(column) }, set: { model.sessionColumns.setVisible($0, for: column) }))
                    .toggleStyle(.checkbox)
            }
            Divider()
            Button("Reset display") { model.sessionGrouping = .thread; model.sessionColumns = SessionColumnLayout() }
                .buttonStyle(CloudControlStyle(flat: true))
        }.zoomFont(size: 13).zoomPadding(16).zoomFrame(width: 310)
    }

    private var header: some View {
        HStack(spacing: 16) {
            Toggle("Select all", isOn: Binding(get: { !rows.isEmpty && selection == Set(rows.map(\.id)) }, set: { selection = $0 ? Set(rows.map(\.id)) : [] }))
                .labelsHidden().toggleStyle(.checkbox).zoomFrame(width: 24)
            ForEach(model.sessionColumns.visible) { column in
                Button {
                    if let sort = column.sortColumn { model.sessionSort.select(sort) }
                } label: {
                    HStack(spacing: 5) {
                        Text(column.title)
                        if column == .session { Text(rows.count.formatted()).foregroundStyle(CloudTheme.secondary) }
                        if let sort = column.sortColumn, model.sessionSort.column == sort {
                            Image(systemName: model.sessionSort.ascending ? "arrow.up" : "arrow.down").zoomFont(size: 10)
                        }
                        Spacer(minLength: 0)
                    }
                }.buttonStyle(.plain).zoomFrame(width: model.sessionColumns.width(for: column), alignment: .leading)
            }
        }.zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
            .zoomPadding(.horizontal, 24).zoomFrame(height: 42)
    }

    @ViewBuilder private var threads: some View {
        if let topics = model.workGroupTopics, !topics.isEmpty {
            let grouped = Set(topics.flatMap { $0.outline.map { "\($0.node.session.source):\($0.node.session.sessionId)" } })
            ForEach(topics) { topic in
                let members = rows.filter { row in topic.outline.contains { $0.node.session.source == row.source && $0.node.session.sessionId == row.sessionID } }
                if !members.isEmpty || model.sessionSearch.isEmpty {
                    groupHeading(topic.id, title: topic.label, count: topic.memberCount)
                    if !collapsed.contains(topic.id) {
                        ForEach(members) { row in tableRow(row) }
                        ForEach(topic.outline.filter { node in !members.contains { $0.source == node.node.session.source && $0.sessionID == node.node.session.sessionId } }) { node in
                            Text("\(node.node.name) · Not on this computer").zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                                .frame(maxWidth: .infinity, alignment: .leading).zoomPadding(.horizontal, 64).zoomPadding(.vertical, 12)
                        }
                    }
                }
            }
            ungrouped(rows.filter { !grouped.contains("\($0.source):\($0.sessionID)") })
        } else if !model.workTopics.isEmpty {
            let topics = model.workTopics
            let grouped = Set(topics.flatMap { $0.sessions.map { "\($0.source):\($0.sessionId)" } })
            ForEach(topics) { topic in
                let members = rows.filter { row in topic.sessions.contains { $0.source == row.source && $0.sessionId == row.sessionID } }
                if !members.isEmpty {
                    groupHeading(topic.id, title: topic.name, summary: topic.summary, count: members.count)
                    if !collapsed.contains(topic.id) { ForEach(members) { row in tableRow(row) } }
                }
            }
            ungrouped(rows.filter { !grouped.contains("\($0.source):\($0.sessionID)") })
        } else {
            Text("Task grouping is not available yet. Your sessions are listed below.")
                .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(16)
            ForEach(rows) { row in tableRow(row) }
        }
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
                    HStack { Text(title).zoomFont(size: 13, weight: .semibold); Text(count.formatted()).foregroundStyle(CloudTheme.secondary) }
                    if !summary.isEmpty { Text(summary).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(3) }
                }
                Spacer()
            }.frame(maxWidth: .infinity, alignment: .leading).zoomPadding(.horizontal, 24).zoomPadding(.vertical, 14)
        }.buttonStyle(.plain).background(CloudTheme.card).accessibilityValue(collapsed.contains(id) ? "Collapsed" : "Expanded")
    }

    private func tableRow(_ row: LocalSessionRow) -> some View {
        HStack(spacing: 16) {
            Toggle("Select \(row.title)", isOn: Binding(get: { selection.contains(row.id) }, set: { if $0 { selection.insert(row.id) } else { selection.remove(row.id) } }))
                .labelsHidden().toggleStyle(.checkbox).zoomFrame(width: 24)
            ForEach(model.sessionColumns.visible) { column in
                cell(column, row: row).zoomFrame(width: model.sessionColumns.width(for: column), alignment: .leading)
            }
        }.zoomFont(size: 12).zoomPadding(.horizontal, 24).zoomFrame(height: 60)
            .background(selection.contains(row.id) ? CloudTheme.hover : CloudTheme.background)
            .contentShape(Rectangle()).contextMenu {
                Button("Open session") { model.selectedLocalSession = row }
                Button(model.hiddenSessionIDs.contains(row.id) ? "Unhide" : "Hide") { Task { await model.setSessionsHidden(keys: [row.id], hidden: !model.hiddenSessionIDs.contains(row.id)) } }
            }
            .overlay(alignment: .bottom) { Divider().overlay(CloudTheme.border) }
    }

    @ViewBuilder private func cell(_ column: SessionColumn, row: LocalSessionRow) -> some View {
        switch column {
        case .session:
            Button { model.selectedLocalSession = row } label: {
                HStack(spacing: 10) {
                    AgentIconView(source: row.iconSource, size: 22)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(row.title).zoomFont(size: 13, weight: .medium).lineLimit(1)
                        Text([(row.relay?.registration?.name).map { "@" + $0 }, row.project].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                            .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.buttonStyle(.plain)
        case .machine: Text(ProcessInfo.processInfo.hostName).lineLimit(1)
        case .status: Text(model.sessionSearchSource.snapshot(model: model, relay: relay).metadata[row.id]?.status ?? "Unknown")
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
                    .labelsHidden().toggleStyle(RelaySwitchStyle()).disabled(!relay.canToggle(session, presence: presence) || model.hiddenSessionIDs.contains(row.id))
                    .help(relay.switchHelp(session, presence: presence))
            } else { Text("Unavailable").foregroundStyle(CloudTheme.secondary) }
        case .upload:
            if let upload = row.upload {
                HStack(spacing: 4) {
                    SessionStatusCell(state: model.uploadState(for: upload), stopping: model.stoppingUploads.contains(row.id))
                    Text(model.uploadState(for: upload).label(for: upload)).lineLimit(1)
                }
            } else { Text("Indexing").foregroundStyle(CloudTheme.secondary) }
        }
    }

    private var bulkActions: some View {
        HStack(spacing: 12) {
            Text("\(selection.count) selected")
            Button("Receive messages") { for row in rows where selection.contains(row.id) { if let session = row.relay, relay.canToggle(session, presence: relay.presence(of: session)) { relay.requestRelay(true, for: session) } } }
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
