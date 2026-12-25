import RelayDesktopCore
import SwiftUI

/// The window's left panel outside Settings: Orchestrator, Inbox,
/// Sessions and Saved views. `gtk/src/ui/shell/navigation.rs` on Linux
/// and Windows.
struct WorkspaceNavigation: View {
    /// The panel's width; Settings' panel matches it.
    static let width: CGFloat = 272
    var relay: RelayModel
    var updater: AppUpdater
    @Environment(AppModel.self) private var model
    /// Nil until the person opens or closes Saved views; it starts closed
    /// while there are none.
    @AppStorage("workspaceNavigation.savedViewsOpen") private var savedViewsOpen: Bool?

    var body: some View {
        let views = model.savedSessionViews.views
        let current = model.page == .sessions ? model.currentSavedSessionView : nil
        VStack(spacing: 0) {
        ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                if model.skipPanel.isEnabled {
                SidebarRow(title: WorkspaceSidebarCopy.home, symbol: "point.3.connected.trianglepath.dotted", selected: model.page == .home) {
                    model.showHome()
                }
                }
                // No counts beside the items: the sidebar is a plain list of places.
                SidebarRow(title: OwnerInboxCopy.title, symbol: "tray",
                           selected: model.page == .ownerInbox) {
                    model.showOwnerInbox()
                }
                SidebarRow(title: WorkspaceSidebarCopy.sessions, symbol: "list.bullet.rectangle",
                           selected: model.page == .sessions && current == nil) {
                    model.showLocalSessions(search: "")
                }
                SidebarRow(title: WorkspaceSidebarCopy.agents, symbol: "person.3", selected: model.page == .agents) {
                    model.showAgents()
                }
                .help("Orchestrators, the agents they spawned and their tasks")

                let open = savedViewsOpen ?? !views.isEmpty
                SidebarDisclosure(title: WorkspaceSidebarCopy.savedViews, open: open) { savedViewsOpen = !open }
                    .zoomPadding(.top, 22)
                if open {
                    if views.isEmpty {
                        Text(WorkspaceSidebarCopy.noSavedViews)
                            .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                            .zoomPadding(.horizontal, 10).zoomPadding(.vertical, 4)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(views) { view in
                        SidebarRow(title: view.name, symbol: "line.3.horizontal.decrease",
                                   selected: current?.id == view.id,
                                   tag: model.savedSessionViews.defaultID == view.id ? WorkspaceSidebarCopy.startTag : nil) {
                            model.applySessionView(view)
                        }
                        .contextMenu {
                            let starts = model.savedSessionViews.defaultID == view.id
                            Toggle(starts ? WorkspaceSidebarCopy.opensAtStart : WorkspaceSidebarCopy.openAtStart, isOn: Binding(
                                get: { starts },
                                set: { model.savedSessionViews.setDefault($0 ? view.id : nil) }))
                            Divider()
                            Button(WorkspaceSidebarCopy.deleteView, role: .destructive) { model.savedSessionViews.delete(view.id) }
                        }
                    }
                }
            }
            .zoomPadding(10)
        }
        Divider().overlay(CloudTheme.border)
        HeaderAccountButton(relay: relay, updater: updater, expanded: true).zoomPadding(.horizontal, 16).zoomPadding(.vertical, 4)
        }
        .zoomFrame(width: Self.width)
        .background(CloudTheme.sidebar)
        // Your machines come from the roster: read it when the panel shows
        // and every minute after, on top of the core's change events.
        .task(id: model.workspaceID) {
            while !Task.isCancelled {
                await model.relay.refresh(.roster)
                try? await Task.sleep(for: .seconds(60))
            }
        }
        // Needs your input's count: the core answers from what it last
        // listed, so it is read every few seconds, as on Linux.
        .task(id: model.readIdentity) {
            while !Task.isCancelled {
                await model.ownerInbox.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    private func symbol(_ kind: WorkspaceMachine.Kind) -> String {
        switch kind {
        case .thisComputer: return "laptopcomputer"
        case .desktop: return "desktopcomputer"
        case .cloud: return "cloud"
        case .servers: return "server.rack"
        }
    }
}

/// A section heading that opens and closes the rows under it.
struct SidebarDisclosure: View {
    let title: String
    let open: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 4) {
                Text(title)
                Image(systemName: open ? "chevron.down" : "chevron.right").zoomFont(size: 8, weight: .medium)
                Spacer(minLength: 0)
            }
            .zoomFont(size: 12, weight: .regular)
            .foregroundStyle(CloudTheme.placeholder)
            .zoomPadding(.horizontal, 10).zoomPadding(.top, 6).zoomPadding(.bottom, 4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(.isHeader)
        .accessibilityValue(open ? "Expanded" : "Collapsed")
    }
}

/// A row in the window's left panel: an icon, a title, and an optional tag,
/// count, live dot or badge.
struct SidebarRow: View {
    let title: String
    var symbol: String?
    var icon: AnyView?
    var selected = false
    var count: Int?
    var live = false
    var badge: String?
    var tag: String?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Group {
                    if let icon { icon } else if let symbol { Image(systemName: symbol) }
                }
                .zoomFrame(width: 18)
                Text(title).lineLimit(1).truncationMode(.tail)
                    .fontWeight(selected ? .medium : .regular)
                    .foregroundStyle(selected ? CloudTheme.foreground : CloudTheme.secondary)
                Spacer(minLength: 4)
                if let tag {
                    Text(tag).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(1).fixedSize()
                }
                if let badge {
                    Circle().fill(CloudTheme.primary).zoomFrame(width: 6, height: 6)
                        .accessibilityLabel(badge + " available")
                        .help(badge + " available")
                }
                if let count {
                    HStack(spacing: 4) {
                        if live { Circle().fill(CloudTheme.success).zoomFrame(width: 5, height: 5) }
                        Text(count.formatted()).zoomFont(.caption).monospacedDigit()
                    }
                    .foregroundStyle(CloudTheme.secondary)
                }
            }
            .zoomFont(size: 13, weight: .regular)
            .zoomPadding(.leading, 7).zoomPadding(.trailing, 6).zoomFrame(height: 30)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(NavButtonStyle(kind: .sidebar, isSelected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The main title bar's breadcrumbs: parents muted and clickable, the
/// current place in ink, separated by a faint chevron.
struct Breadcrumbs<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: 6) { content }
            .zoomFont(size: 13)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct BreadcrumbParent: View {
    let title: String
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Text(title).lineLimit(1)
                .foregroundStyle(hovering ? CloudTheme.foreground : CloudTheme.secondary)
        }
        .buttonStyle(.plain).fixedSize()
        .onHover { hovering = $0 }
        .help(title)
    }
}

struct BreadcrumbSeparator: View {
    var body: some View {
        Image(systemName: "chevron.right").zoomFont(size: 11, weight: .medium)
            .foregroundStyle(CloudTheme.placeholder).accessibilityHidden(true)
    }
}

struct BreadcrumbCurrent: View {
    let title: String

    var body: some View {
        Text(title).fontWeight(.medium).foregroundStyle(CloudTheme.foreground).lineLimit(1)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Your machines' page for another computer: its agents on the relay. An
/// agent opens to its session, read from Agent Relay's history.
struct MachinePage: View {
    let machineID: String
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @State private var open: RosterAgent?

    private var citedAgent: RosterAgent? {
        guard let citation = model.remoteSkipCitation, citation.owner == model.readIdentity,
              citation.machine == machineID, let key = citation.agent.sharedSessionKey,
              !model.hiddenSessionIDs.contains(key) else { return nil }
        return citation.agent
    }

    var body: some View {
        let machine = model.machines.first { $0.id == machineID }
        let groups = machine?.agentGroups(in: model.relay.roster) ?? []
        let agents = groups.flatMap(\.agents)
        Group {
            if let open {
                RemoteSessionView(agent: open) { self.open = nil }
                    .id(open.address ?? open.name)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 10) {
                        Text(machine?.name ?? machineID).zoomFont(size: 15, weight: .medium).lineLimit(1)
                        Text(agents.count == 1 ? "1 agent on the relay" : "\(agents.count) agents on the relay")
                            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        Spacer(minLength: 0)
                    }
                    .zoomPadding(.horizontal, 24).zoomFrame(height: 52)
                    Divider().overlay(CloudTheme.border)
                    if agents.isEmpty {
                        Text("No agents from this computer are on the relay right now.")
                            .zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                            .zoomPadding(24)
                        Spacer(minLength: 0)
                    } else {
                        ScrollView {
                            LazyVStack(spacing: 0) {
                                ForEach(groups.indices, id: \.self) { index in
                                    // Cloud servers lists its agents server by server.
                                    if let title = groups[index].title {
                                        Text(title).zoomFont(size: 12, weight: .medium)
                                            .foregroundStyle(CloudTheme.secondary)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                            .zoomPadding(.horizontal, 24).zoomPadding(.top, 14).zoomPadding(.bottom, 6)
                                    }
                                    ForEach(groups[index].agents, id: \.name) { agent in
                                        MachineAgentRow(agent: agent) { open = agent }
                                        Divider().overlay(CloudTheme.border)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .onChange(of: machineID) { open = citedAgent }
        .onChange(of: citedAgent, initial: true) { open = citedAgent }
    }
}

private struct MachineAgentRow: View {
    let agent: RosterAgent
    let openSession: () -> Void
    @Environment(AppModel.self) private var model

    var body: some View {
        let activity = ChatActivity(agent: agent)
        HStack(spacing: 12) {
            Button(action: openSession) {
                HStack(spacing: 12) {
                    AgentIconView(source: agent.provider ?? "", size: 24)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(agent.name).zoomFont(size: 13, weight: .medium).lineLimit(1)
                            .foregroundStyle(CloudTheme.foreground)
                        Text(MachineAgentRow.detail(agent)).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    HStack(spacing: 5) {
                        Circle().fill(activity == .working ? CloudTheme.success : CloudTheme.secondary)
                            .zoomFrame(width: 6, height: 6)
                        Text(activity.title)
                    }
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    .zoomFrame(width: 90, alignment: .leading)
                }
                .zoomPadding(.horizontal, 8).zoomPadding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(NavButtonStyle(kind: .sidebar))
            .help("Open the session")
            Button("Message") {
                model.messageEndpoint = agent.address ?? agent.name
                model.isComposingMessage = true
            }
            .buttonStyle(CloudControlStyle(flat: true, height: 28))
        }
        .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 4)
    }

    static func detail(_ agent: RosterAgent) -> String {
        let parts = [agent.activity?.doing, agent.activity?.repo, agent.activity?.branch]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        return parts.isEmpty ? agent.description : parts.joined(separator: " · ")
    }
}

/// Another computer's agent's session, as Agent Relay's history has it:
/// newest page first, older pages on request.
struct RemoteSessionView: View {
    let agent: RosterAgent
    let back: () -> Void
    @Environment(AppModel.self) private var model
    @State private var events: [SessionEvent] = []
    @State private var cursor: String?
    @State private var loading = false
    @State private var error: String?
    @State private var loaded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Button { back() } label: { Label("Back", systemImage: "chevron.left") }
                    .buttonStyle(CloudControlStyle(flat: true, height: 30))
                AgentIconView(source: agent.provider ?? "", size: 24)
                VStack(alignment: .leading, spacing: 2) {
                    Text(agent.name).zoomFont(size: 14, weight: .medium).lineLimit(1)
                    Text(MachineAgentRow.detail(agent)).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
                Button("Message") {
                    model.messageEndpoint = agent.address ?? agent.name
                    model.isComposingMessage = true
                }
                .buttonStyle(CloudControlStyle(flat: true, height: 30))
            }
            .zoomPadding(.horizontal, 20).zoomFrame(height: 56)
            Divider().overlay(CloudTheme.border)
            content
        }
        .task { await load() }
    }

    @ViewBuilder private var content: some View {
        if agent.sessionId?.isEmpty ?? true {
            note("This agent hasn't shared a session with Agent Relay.")
        } else if !loaded {
            HStack(spacing: 6) { ProgressView().controlSize(.small); Text("Reading the session…") }
                .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(24)
            Spacer(minLength: 0)
        } else if let error, events.isEmpty {
            note(error)
        } else if events.isEmpty {
            note("Nothing from this session has reached Agent Relay's history yet.")
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    if cursor != nil {
                        Button(loading ? "Reading…" : "Show earlier") { Task { await load() } }
                            .buttonStyle(CloudControlStyle(flat: true, height: 28))
                            .disabled(loading)
                    }
                    ForEach(events, id: \.id) { event in RemoteEventRow(event: event) }
                }
                .zoomPadding(24)
                .frame(maxWidth: 820, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .defaultScrollAnchor(.bottom)
        }
    }

    private func note(_ text: String) -> some View {
        VStack(alignment: .leading) {
            Text(text).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).zoomPadding(24)
            Spacer(minLength: 0)
        }
    }

    private func load() async {
        guard let id = agent.sessionId, !id.isEmpty, !loading else { return }
        let identity = model.readIdentity
        loading = true
        defer { loading = false; loaded = true }
        do {
            let page = try await model.client.chatHistory(ChatHistoryParams(cursor: cursor, sessionId: id, source: agent.provider))
            // An answer read for another person or workspace lands nowhere.
            guard identity == model.readIdentity else { return }
            // Pages come newest first; the view reads oldest to newest.
            events = page.events.sorted { ($0.ts ?? "") < ($1.ts ?? "") } + events
            cursor = page.nextCursor
            error = nil
        } catch {
            guard identity == model.readIdentity else { return }
            self.error = error.localizedDescription
        }
    }
}

private struct RemoteEventRow: View {
    let event: SessionEvent

    var body: some View {
        let text = (event.content ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if let tool = event.toolName {
            Label("\(tool)\(event.toolStatus.map { " · \($0)" } ?? "")", systemImage: "wrench.and.screwdriver")
                .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
        } else if !text.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text(event.actorName ?? (event.actorRole == "user" ? "You" : "Agent"))
                    .zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
                ChatMarkdownView(text, conversation: true).textSelection(.enabled)
            }
        }
    }
}
