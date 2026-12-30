import RelayDesktopCore
import SwiftUI

struct ChatPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.windowIsVisible) private var windowIsVisible
    var relay: RelayModel

    @State private var filter: ChatStatusFilter = .running
    @State private var harness = ""
    @State private var project = ""
    @State private var machine = ""
    @State private var search = ""
    @State private var showsAgents = true
    @State private var showingDirectFor: ChatAgent.ID?
    @State private var now = currentTimeMs()

    private var query: String { search.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var agents: [ChatAgent] {
        let localRows = model.chatSessionRows.map { $0.withTitle(relay.displayedTitle(for: $0)) }
        return ChatAgent.list(rows: localRows, roster: relay.roster, localAgents: relay.agents,
                              summaries: relay.titleOverviews.mapValues(\.description), now: now)
    }

    var body: some View {
        let agents = agents
        let selected = agents.first { $0.id == model.selectedChatAgent }
        let address = selected.flatMap(directAddress)
        let account = relay.sendAccountToken
        HSplitView {
            if showsAgents {
                sidebar(agents.filter { !isHidden($0) }).zoomFrame(minWidth: 228, idealWidth: 292, maxWidth: 458)
            }
            VStack(spacing: 0) {
                conversationHeader(selected)
                Divider().overlay(CloudTheme.border)
                if let selected {
                    conversation(selected, address: address).id(selected.id)
                } else {
                    ContentUnavailableView {
                        Label("Chat with any agent on this computer", systemImage: "bubble.left.and.bubble.right")
                    } description: {
                        Text(showsAgents ? "Pick an agent on the left to follow its conversation." : "Show the agent list to pick a conversation.")
                    }
                }
            }
            .frame(minWidth: 300, maxWidth: .infinity, maxHeight: .infinity)
        }
        .onChange(of: address, initial: true) { _, address in
            if relay.sendAccountToken == account { relay.showChatConversation(address) }
        }
        .onDisappear {
            if relay.sendAccountToken == account { relay.showChatConversation(nil) }
        }
        .onChange(of: model.selectedChatAgent) { _, selected in
            model.showsSessionDetails = false
            if showingDirectFor != selected { showingDirectFor = nil }
        }
        .task(id: windowIsVisible && model.isCoreConnected) {
            guard windowIsVisible, model.isCoreConnected else { return }
            while !Task.isCancelled {
                now = currentTimeMs()
                await relay.refreshChatInbox()
                do { try await Task.sleep(for: .seconds(15)) } catch { return }
            }
        }
    }

    private func isHidden(_ agent: ChatAgent) -> Bool {
        guard case .local(let row) = agent.destination else { return false }
        return model.hiddenSessionIDs.contains(row.id)
    }

    private func unread(_ agent: ChatAgent) -> Int {
        agent.relayNames.compactMap { relay.chatUnread[$0.lowercased()] }.max() ?? 0
    }

    private func included(_ agent: ChatAgent) -> Bool {
        return filter.includes(agent.activity)
            && (harness.isEmpty || agent.source == harness)
            && (project.isEmpty || agent.project == project)
            && (machine.isEmpty || agent.machine == machine)
            && agent.matches(query)
            && (agent.isYours || !query.isEmpty || unread(agent) > 0 || agent.id == model.selectedChatAgent)
    }

    private func sidebar(_ agents: [ChatAgent]) -> some View {
        let visible = agents.filter(included)
        let new = visible.filter { unread($0) > 0 }
        let read = visible.filter { unread($0) == 0 }
        return VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                TextField("Search agents and summaries", text: $search).textFieldStyle(.roundedBorder)
                Picker("Status", selection: $filter) {
                    ForEach(ChatStatusFilter.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                dimension("Harness", all: "Any harness", values: agents.map(\.source),
                          selection: $harness, label: AgentIconView.name(for:))
                dimension("Project", all: "Any project", values: agents.map(\.project), selection: $project)
                dimension("Machine", all: "Any machine", values: agents.map(\.machine), selection: $machine)
            }
            .zoomPadding(12)
            Divider().overlay(CloudTheme.border)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    if visible.isEmpty {
                        Text(agents.isEmpty ? "No agents are running on this computer." : "No agents match these filters.")
                            .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(12)
                    }
                    section("New messages", rows: new)
                    section("All agents", rows: read.filter(\.isLocal))
                    section("Agents elsewhere", rows: read.filter { !$0.isLocal })
                    if filter == .all, model.canLoadMoreSessions {
                        Button("Load more sessions") { Task { await model.loadMoreSessions() } }
                            .disabled(model.isLoadingSessions).zoomPadding(8)
                    }
                }
                .zoomPadding(8)
            }
        }
        .background(CloudTheme.sidebar)
    }

    private func dimension(_ title: String, all: String, values: [String], selection: Binding<String>,
                           label: @escaping (String) -> String = { $0 }) -> some View {
        let choices = Set(values.filter { !$0.isEmpty } + [selection.wrappedValue].filter { !$0.isEmpty })
            .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
        return Picker(title, selection: selection) {
            Text(all).tag("")
            ForEach(choices, id: \.self) { Text(label($0)).tag($0) }
        }
    }

    @ViewBuilder private func section(_ title: String, rows: [ChatAgent]) -> some View {
        if !rows.isEmpty {
            Text(title).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                .zoomPadding(.horizontal, 8).zoomPadding(.top, 8).accessibilityAddTraits(.isHeader)
            ForEach(rows) { agent in agentButton(agent) }
        }
    }

    private func agentButton(_ agent: ChatAgent) -> some View {
        let selected = model.selectedChatAgent == agent.id
        let count = unread(agent)
        return Button {
            showingDirectFor = agent.isLocal && count > 0 ? agent.id : nil
            model.selectedChatAgent = agent.id
        } label: {
            HStack(alignment: .top, spacing: 8) {
                AgentIconView(source: agent.source, size: 18)
                VStack(alignment: .leading, spacing: 3) {
                    Text(agent.name).zoomFont(size: 13, weight: .semibold).lineLimit(1)
                    Text(agent.isLocal ? agent.activity.title : "\(agent.activity.title) · \(agent.machine)")
                        .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    if !agent.summary.isEmpty {
                        Text(agent.summary).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(2)
                    }
                }
                Spacer(minLength: 0)
                if count > 0 {
                    Text(count.formatted()).zoomFont(.caption).monospacedDigit()
                        .zoomPadding(.horizontal, 6).zoomPadding(.vertical, 2)
                        .foregroundStyle(.white).background(CloudTheme.primary, in: Capsule())
                        .accessibilityLabel(count == 1 ? "1 unread message" : "\(count) unread messages")
                }
            }
            .zoomPadding(8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(NavButtonStyle(kind: .sidebar, isSelected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .onAppear {
            if case .local(let row) = agent.destination { relay.preloadTitle(row) }
        }
    }

    private func conversationHeader(_ selected: ChatAgent?) -> some View {
        HStack(spacing: 10) {
            Button { showsAgents.toggle() } label: { Image(systemName: "sidebar.left") }
                .buttonStyle(NavButtonStyle(kind: .icon))
                .accessibilityLabel(showsAgents ? "Hide agent list" : "Show agent list")
                .help(showsAgents ? "Hide agent list" : "Show agent list")
            if let selected {
                if case .local(let row) = selected.destination, showingDirectFor != selected.id {
                    SessionTitleEditor(state: relay.titleState(for: row),
                                       preload: { relay.preloadTitle(row) },
                                       save: { title in Task { await relay.setSessionTitle(title, for: row) } })
                        .id(row.id)
                } else {
                    Text(selected.name).zoomFont(.headline).lineLimit(1)
                }
                Text(selected.activity.title).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
            } else {
                Text("Chat").zoomFont(.headline)
            }
            Spacer(minLength: 0)
            if let selected, case .local(let row) = selected.destination {
                if !isHidden(selected), row.relay?.registration?.isProvisional == false {
                    Button(showingDirectFor == selected.id ? "Session transcript" : "Direct messages") {
                        showingDirectFor = showingDirectFor == selected.id ? nil : selected.id
                    }
                    .buttonStyle(CloudControlStyle(flat: true, height: 30))
                }
                if showingDirectFor != selected.id {
                    Button { model.showsSessionDetails.toggle() } label: { Label("Details", systemImage: "sidebar.right") }
                        .buttonStyle(CloudControlStyle(flat: true, height: 30))
                        .accessibilityValue(model.showsSessionDetails ? "Expanded" : "Collapsed")
                }
            }
        }
        .zoomPadding(.horizontal, 14).zoomFrame(height: 44)
    }

    private func directAddress(_ agent: ChatAgent) -> String? {
        switch agent.destination {
        case .elsewhere(_, let address): return address
        case .local(let row):
            guard !isHidden(agent), showingDirectFor == agent.id, let registration = row.relay?.registration, !registration.isProvisional else { return nil }
            return registration.address
        }
    }

    @ViewBuilder private func conversation(_ agent: ChatAgent, address: String?) -> some View {
        if let address {
            ChatDirectConversation(relay: relay, name: agent.name, address: address, client: model.client,
                                   sessionID: ChatUploadedSession.sessionID(of: agent, client: model.client),
                                   source: agent.source, isYours: agent.isYours).id(address)
        } else if case .local(let row) = agent.destination {
            LocalTranscriptView(row: row, client: model.client, relay: relay, chatActivity: agent.activity)
        }
    }
}

private struct ChatDirectConversation: View {
    var relay: RelayModel
    let name: String
    let address: String
    /// An agent elsewhere's uploaded session, shown with your messages.
    let sessionID: String?
    let source: String
    let isYours: Bool
    @Environment(AppModel.self) private var model
    @Environment(\.windowIsVisible) private var windowIsVisible
    @State private var uploaded: ChatUploadedSession
    @State private var position = TranscriptScrollState()
    @State private var userScrolling = false

    init(relay: RelayModel, name: String, address: String, client: CoreClient, sessionID: String?, source: String, isYours: Bool) {
        self.relay = relay
        self.name = name
        self.address = address
        self.sessionID = sessionID
        self.source = source
        self.isYours = isYours
        _uploaded = State(initialValue: ChatUploadedSession(client: client))
    }

    /// What the end of the conversation shows: it is scrolled to when new.
    private struct End: Equatable {
        let message: String?
        let entry: String?
    }

    @ViewBuilder private func item(_ item: ChatTimeline.Item) -> some View {
        switch item {
        case .message(let message): DirectMessageBubble(message: message, markdown: true)
        case .session(let entries):
            ForEach(transcriptGroups(entries), id: \.first!.id) { group in
                TranscriptGroupView(entries: group, source: source,
                                    tableCellBudgets: uploaded.tableBudget.allowances(for: group),
                                    inChat: true, throughRelay: false,
                                    userName: isYours ? nil : ChatTimeline.theirUser)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    var body: some View {
        let history = relay.shownHistory(at: address)
        let items = uploaded.timeline.items(with: history?.messages ?? [])
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 12) {
                        if uploaded.timeline.hasEarlier {
                            Text(ChatTimeline.earlierNote).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                        }
                        if !items.isEmpty {
                            ForEach(items) { item($0) }
                        } else if relay.isLoadingConversation || (sessionID != nil && !uploaded.answered) {
                            ProgressView("Loading conversation…").controlSize(.small)
                        } else if relay.conversationError == nil {
                            Text("No messages yet. Say hello.").foregroundStyle(CloudTheme.secondary)
                        }
                        Color.clear.frame(height: 1).id("chat-end")
                    }
                    .zoomFrame(maxWidth: 760).zoomPadding(.horizontal, 32).zoomPadding(.vertical, 20)
                    .frame(maxWidth: .infinity)
                }
                .onScrollPhaseChange { _, phase, context in
                    if userScrolling || (phase.isScrolling && phase != .animating) {
                        position.update(atLatest: context.geometry.contentSize.height - context.geometry.visibleRect.maxY < 100,
                                        userScrolling: true)
                    }
                    userScrolling = phase.isScrolling && phase != .animating
                }
                .task(id: End(message: history?.messages.last?.id, entry: uploaded.timeline.entries.last?.id)) {
                    guard position.followsLatest else { return }
                    await Task.yield()
                    if !Task.isCancelled, position.followsLatest { proxy.scrollTo("chat-end", anchor: .bottom) }
                }
                if position.showsLatestButton {
                    Button {
                        position.jumpToLatest()
                        proxy.scrollTo("chat-end", anchor: .bottom)
                    } label: { Label("Latest message", systemImage: "arrow.down") }
                    .buttonStyle(CloudControlStyle(height: 28)).zoomPadding(.vertical, 8)
                }
            }
            if let error = uploaded.error {
                Text(error).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                    .zoomFrame(maxWidth: 760, alignment: .leading).zoomPadding(.horizontal, 32).zoomPadding(.bottom, 6)
            }
            if let error = relay.conversationError {
                HStack {
                    Text(error).zoomFont(.caption).foregroundStyle(CloudTheme.warning)
                    Button("Retry") { Task { await relay.refreshConversation(address) } }
                }.zoomPadding(.horizontal, 16)
            }
            Divider().overlay(CloudTheme.border)
            SpawnComposer(relay: relay, name: name, address: address,
                          chatNote: "Sent as a direct message through Agent Relay. Its replies to you show here.", isChat: true)
        }
        .task(id: ChatUploadedSession.Follow(sessionID: sessionID, shown: windowIsVisible && model.isCoreConnected)) {
            await uploaded.follow(.init(sessionID: sessionID, shown: windowIsVisible && model.isCoreConnected),
                                  connection: { model.uploadConnectionRevision })
        }
    }
}
