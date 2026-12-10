import RelayDesktopCore
import SwiftUI

/// Sessions' list of agent chats beside an open chat: Chats, filtered to
/// all, needing the person or active, or Topics: the pipeline's work groups
/// when they could be read, else Skip's projects, labeled as Skip's. As the
/// dashboard's Agent chats; `gtk/src/ui/agent_chats.rs` on Linux and
/// Windows. The end of the chats coming into view draws the next chats
/// read, then reads older ones; **Show hidden** lists the hidden chats,
/// each with **Unhide**.
struct AgentChatsPanel: View {
    enum Mode: String, CaseIterable { case chats = "Chats", topics = "Topics" }
    enum Filter: String, CaseIterable { case all = "All", needsYou = "Needs you", active = "Active" }

    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @AppStorage("agentChats.mode") private var mode = Mode.chats
    @State private var filter = Filter.all
    @State private var search = ""
    /// The most chats drawn; it grows as the end of the list is reached.
    @State private var drawnLimit = AgentChatsPanel.drawnStep

    static let drawnStep = 300
    /// The list's width.
    static let width: CGFloat = 380
    static let showHidden = "Show hidden"
    static let hidden = "Hidden"
    static let unhide = "Unhide"

    /// What the end of the list waits on: a results update, an older page
    /// read, a read finishing, or more chats drawn.
    private struct EndKey: Equatable {
        let generation: Int
        let olderPages: Int
        let loading: Bool
        let drawn: Int
    }

    /// How often open Topics reads the work groups again.
    static let workGroupsRefresh: Duration = .seconds(60)

    /// What starts the panel's reads again when it changes.
    private struct Reads: Hashable {
        var identity: String
        var connected: Bool
        var topics = false
    }

    var body: some View {
        let needs = model.needsYouSessionIDs
        let now = currentTimeMs()
        // The header's search, a machine and a saved view filter the chats.
        let matching = model.sessionResults.rows
        let needing = matching.filter { needs.contains($0.sessionID) }
        let active = matching.filter { $0.relay?.isActive(nowMs: now) == true }
        VStack(alignment: .leading, spacing: zoom.scale(10)) {
            Picker("", selection: $mode) {
                ForEach(Mode.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented).labelsHidden()
            if mode == .topics {
                TextField("Search topics", text: $search).textFieldStyle(.roundedBorder)
            }
            if mode == .chats {
                HStack(spacing: zoom.scale(4)) {
                    chip(.all, count: matching.count)
                    chip(.needsYou, count: needing.count)
                    chip(.active, count: active.count)
                }
                if !model.hiddenSessionIDs.isEmpty || model.showHiddenSessions {
                    Toggle(Self.showHidden, isOn: Binding { model.showHiddenSessions } set: { model.showHiddenSessions = $0 })
                        .toggleStyle(.checkbox).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
                let shown = filter == .all ? matching : filter == .needsYou ? needing : active
                // The last row drawn, or an empty list, draws the next chats
                // read and then, under All, reads older history: again after
                // each results update and each read, so a page that added no
                // match goes on. Needing you and active chats are recent.
                let drawn = shown.prefix(drawnLimit)
                let end = drawn.last?.id
                let more = shown.count > drawnLimit
                let key = EndKey(generation: model.sessionResults.generation, olderPages: model.sessionOlderPages,
                                 loading: model.isLoadingSessions, drawn: drawnLimit)
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(drawn, id: \.id) { row in
                            let hidden = model.hiddenSessionIDs.contains(row.id)
                            AgentChatRow(row: row, needsYou: needs.contains(row.sessionID), active: row.relay?.isActive(nowMs: now) == true,
                                         selected: model.selectedLocalSession?.id == row.id,
                                         unhide: hidden ? { Task { await model.setSessionsHidden(keys: [row.id], hidden: false) } } : nil) {
                                model.selectedLocalSession = row
                            }
                            .task(id: row.id == end ? key : nil) { if row.id == end { reachedEnd(more: more) } }
                            Divider().overlay(CloudTheme.border)
                        }
                        if filter == .all && shown.isEmpty {
                            Color.clear.zoomFrame(height: 1).accessibilityHidden(true)
                                .task(id: key) { loadMoreIfNeeded() }
                        }
                    }
                }
                .onChange(of: filter) { drawnLimit = Self.drawnStep }
                .onChange(of: model.sessionSearch) { drawnLimit = Self.drawnStep }
            } else {
                let source = model.topicsSource
                Text(source.label).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                switch source {
                case let .workGroups(all):
                    TimelineView(.periodic(from: .now, by: 30)) { context in
                        let topics = all.map { $0.refreshed(at: context.date) }.filter { $0.matches(search) }
                        VStack(alignment: .leading, spacing: zoom.scale(10)) {
                            if topics.isEmpty {
                                Text(search.isEmpty ? WorkGroupsCopy.empty : WorkGroupsCopy.noMatch)
                                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(.vertical, 8)
                            }
                            ScrollView {
                                LazyVStack(spacing: 0) {
                                    ForEach(topics) { topic in
                                        WorkGroupTopicRow(topic: topic)
                                        Divider().overlay(CloudTheme.border)
                                    }
                                }
                            }
                        }
                    }
                case .skipProjects:
                    let topics = model.workTopics.filter {
                        search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) || $0.summary.localizedCaseInsensitiveContains(search)
                    }
                    if topics.isEmpty {
                        TopicsEmptyState(searching: !search.isEmpty)
                    }
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(topics) { topic in
                                WorkTopicRow(topic: topic)
                                Divider().overlay(CloudTheme.border)
                            }
                        }
                    }
                }
            }
        }
        .zoomPadding(12)
        .zoomFrame(width: Self.width)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(CloudTheme.sidebar)
        // Skip's projects feed Needs you and Topics' fallback: read once per
        // person and workspace, and again after the core reconnects.
        .task(id: Reads(identity: model.readIdentity, connected: model.isCoreConnected)) {
            if model.projects == nil { await model.refreshProjects() }
        }
        // Work groups are read on entering Topics, after a reconnect or a
        // change of person or workspace, and again while Topics stays open,
        // so new work and withdrawn access show without reopening it.
        .task(id: Reads(identity: model.readIdentity, connected: model.isCoreConnected, topics: mode == .topics)) {
            guard mode == .topics else { return }
            while !Task.isCancelled {
                await model.refreshWorkGroups()
                try? await Task.sleep(for: Self.workGroupsRefresh)
            }
        }
    }

    /// The end of the chats drawn came into view: draw the next ones already
    /// read, or under All read older history.
    private func reachedEnd(more: Bool) {
        if more { drawnLimit += Self.drawnStep } else if filter == .all { loadMoreIfNeeded() }
    }

    /// Reads older history: the core's next query page, kept below the
    /// pages already read, or a longer list from a core that does not page.
    private func loadMoreIfNeeded() {
        guard model.sessionResults.generation > 0, !model.sessionResults.isPending, model.canLoadMoreSessions else { return }
        // Not cancelled with the row's task: a results update mid-read must
        // not abort the read.
        Task { await model.loadMoreSessions() }
    }

    private func chip(_ value: Filter, count: Int) -> some View {
        Button { filter = value } label: {
            HStack(spacing: 4) {
                Text(value.rawValue).foregroundStyle(filter == value ? CloudTheme.foreground : CloudTheme.secondary)
                Text(count.formatted()).foregroundStyle(CloudTheme.secondary).monospacedDigit()
            }
            .zoomFont(size: 12, weight: filter == value ? .medium : .regular)
            .zoomPadding(.horizontal, 8).zoomFrame(height: 26)
        }
        .buttonStyle(NavButtonStyle(kind: .sidebar, isSelected: filter == value))
    }
}

private struct AgentChatRow: View {
    let row: LocalSessionRow
    let needsYou: Bool
    let active: Bool
    let selected: Bool
    /// Shows the chat again; set on a hidden chat only.
    var unhide: (() -> Void)?
    let action: () -> Void

    var body: some View {
        HStack(spacing: 4) {
            open
            if let unhide {
                Button(AgentChatsPanel.unhide, action: unhide)
                    .buttonStyle(CloudControlStyle(flat: true, height: 24, horizontalPadding: 8)).zoomFont(size: 11)
                    .accessibilityLabel("\(AgentChatsPanel.unhide) \(row.title)")
            }
        }
    }

    private var open: some View {
        Button(action: action) {
            HStack(alignment: .top, spacing: 10) {
                AgentIconView(source: row.iconSource, size: 28)
                    .overlay(alignment: .bottomTrailing) {
                        Circle().fill(needsYou ? CloudTheme.warning : active ? CloudTheme.success : CloudTheme.secondary)
                            .zoomFrame(width: 8, height: 8)
                            .background(Circle().fill(CloudTheme.sidebar).zoomPadding(-2))
                    }
                VStack(alignment: .leading, spacing: 3) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(row.title).zoomFont(size: 13, weight: .medium).lineLimit(1)
                            .foregroundStyle(CloudTheme.foreground)
                        Spacer(minLength: 6)
                        Text(WorkTopic.age(of: row.updatedAt)).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                    }
                    HStack(spacing: 6) {
                        if needsYou {
                            Label("Needs you", systemImage: "exclamationmark.triangle")
                                .foregroundStyle(CloudTheme.warning)
                        }
                        if unhide != nil {
                            Label(AgentChatsPanel.hidden, systemImage: "eye.slash").foregroundStyle(CloudTheme.secondary)
                        }
                        Text(subtitle).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                    .zoomFont(size: 11)
                }
            }
            .zoomPadding(.vertical, 10).zoomPadding(.horizontal, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(NavButtonStyle(kind: .sidebar, isSelected: selected))
    }

    private var subtitle: String {
        let agent = row.relay?.registration?.alias ?? row.relay?.registration?.name
        return [agent, row.project.isEmpty ? nil : row.project].compactMap { $0 }.joined(separator: " · ")
    }
}

/// Why Topics is empty, and a way to ask Cloud for them.
private struct TopicsEmptyState: View {
    let searching: Bool
    @Environment(AppModel.self) private var model
    @State private var asking = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if searching {
                Text(WorkGroupsCopy.noMatch)
            } else if asking || model.projects?.refreshing == true {
                HStack(spacing: 6) { ProgressView().controlSize(.mini); Text("Skip is grouping your chats into topics…") }
            } else if let error = model.projectsError {
                Text(error).foregroundStyle(CloudTheme.warning)
            } else if model.projects == nil {
                HStack(spacing: 6) { ProgressView().controlSize(.mini); Text(HomeCopy.reading) }
            } else {
                Text("No topics yet. Skip groups your chats into topics as your agents work.")
            }
            if !searching, !asking, model.projects?.refreshing != true {
                Button("Group my chats") {
                    asking = true
                    Task { await model.refreshProjects(refresh: true); asking = false }
                }
                .buttonStyle(CloudControlStyle(flat: true, height: 28))
            }
        }
        .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
        .zoomPadding(.vertical, 8)
    }
}
