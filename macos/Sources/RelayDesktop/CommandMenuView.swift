import SwiftUI
import RelayDesktopCore

/// The ⌘K command menu (desktop design Part A §2.7): Go to, the sessions
/// that match, and asking the Orchestrator when nothing does.
struct CommandMenuView: View {
    @Environment(AppModel.self) private var model
    @State private var query = ""
    @State private var highlighted = 0
    @FocusState private var focused: Bool

    private var sessions: [CommandMenuSession] {
        model.localSessionRows
            .filter { !model.hiddenSessionIDs.contains($0.id) }
            .sorted { ($0.updatedAt ?? .distantPast) > ($1.updatedAt ?? .distantPast) }
            .map { row in
                CommandMenuSession(id: row.id, title: row.title,
                                   hint: row.relay?.registration.map { "@\($0.name)" } ?? "",
                                   source: row.iconSource)
            }
    }
    /// In Settings, the menu finds settings (spec Part A §5.2).
    private var findsSettings: Bool { model.page.isSettings }
    private var groups: [CommandMenuGroup] {
        findsSettings ? CommandMenu.settingGroups(query: query)
            : CommandMenu.groups(query: query, sessions: sessions, orchestrator: model.skipPanel.isEnabled)
    }

    var body: some View {
        let groups = self.groups
        let items = groups.flatMap(\.items)
        ZStack(alignment: .top) {
            Color.black.opacity(0.28).ignoresSafeArea()
                .onTapGesture { close() }
            VStack(spacing: 0) {
                HStack(spacing: 12) {
                    Image(systemName: "magnifyingglass").foregroundStyle(CloudTheme.secondary)
                    TextField(findsSettings ? CommandMenuCopy.settingsPlaceholder : CommandMenuCopy.placeholder, text: $query)
                        .textFieldStyle(.plain).zoomFont(size: 14).focused($focused)
                        .onSubmit { choose(items) }
                        .onKeyPress(.downArrow) { highlighted = min(highlighted + 1, max(items.count - 1, 0)); return .handled }
                        .onKeyPress(.upArrow) { highlighted = max(highlighted - 1, 0); return .handled }
                        .onKeyPress(.escape) { close(); return .handled }
                    Text("↵").zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
                        .zoomPadding(.horizontal, 5)
                        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(CloudTheme.border))
                }
                .zoomPadding(.leading, 14).zoomPadding(.trailing, 12).zoomFrame(height: 48)
                Divider().hidden().overlay(CloudTheme.hairline)
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if items.isEmpty {
                            Text(CommandMenuCopy.noMatch).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                                .zoomPadding(16)
                        }
                        ForEach(groups, id: \.title) { group in
                            Text(group.title).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
                                .zoomPadding(.horizontal, 8).zoomPadding(.top, 10).zoomPadding(.bottom, 4)
                            ForEach(group.items) { item in
                                row(item, highlighted: items.firstIndex(of: item) == highlighted)
                            }
                        }
                    }
                    .zoomPadding(.horizontal, 6).zoomPadding(.bottom, 6)
                }
                .zoomFrame(maxHeight: 360)
                Divider().hidden().overlay(CloudTheme.hairline)
                HStack {
                    Text(CommandMenuCopy.footer)
                    Spacer(minLength: 0)
                    Text(CommandMenuCopy.open)
                }
                .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                .zoomPadding(.horizontal, 14).zoomFrame(height: 40)
            }
            .zoomFrame(width: 600)
            .background(RoundedRectangle(cornerRadius: 12).fill(CloudTheme.popover)
                .shadow(color: .black.opacity(0.3), radius: 14, y: 12))
            .clipShape(RoundedRectangle(cornerRadius: 12))
            .zoomPadding(.top, 96)
        }
        .onAppear { focused = true }
        .onChange(of: query) { highlighted = 0 }
    }

    private func row(_ item: CommandMenuItem, highlighted: Bool) -> some View {
        Button { open(item) } label: {
            HStack(spacing: 10) {
                Group {
                    switch item {
                    case .orchestrator: Image(systemName: "point.3.connected.trianglepath.dotted")
                    case .inbox: Image(systemName: "tray")
                    case .sessions: Image(systemName: "list.bullet")
                    case .newSession: Image(systemName: "plus")
                    case .session(let session): AgentIconView(source: session.source, size: 16)
                    case .ask: Image(systemName: "point.3.connected.trianglepath.dotted")
                    case .setting: Image(systemName: "gearshape")
                    }
                }
                .zoomFrame(width: 20)
                Text(item.label).lineLimit(1)
                Spacer(minLength: 8)
                if !item.hint.isEmpty {
                    Text(item.hint).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                }
            }
            .zoomFont(size: 13)
            .zoomPadding(.horizontal, 8).zoomFrame(height: 36)
            .background(RoundedRectangle(cornerRadius: 6).fill(highlighted ? CloudTheme.hover : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private func choose(_ items: [CommandMenuItem]) {
        guard items.indices.contains(highlighted) else { return }
        open(items[highlighted])
    }

    private func close() { model.showsCommandMenu = false }

    private func open(_ item: CommandMenuItem) {
        close()
        switch item {
        case .orchestrator: model.page = .home
        case .inbox: model.showOwnerInbox()
        case .sessions: model.showLocalSessions()
        case .newSession: model.showsNewSession = true
        case .session(let session):
            if let row = model.localSessionRows.first(where: { $0.id == session.id }) {
                model.openSessionFromMenu(row)
            }
        case .setting(_, let page):
            model.page = .settings(SettingsPane(rawValue: page) ?? .general)
        case .ask(let question):
            let panel = model.skipPanel
            model.page = .home
            guard panel.isEnabled, panel.draft.isEmpty else { return }
            panel.draft = question
            Task {
                await panel.sendLocal(taskTopics: model.workGroupTopics, taskOwner: model.readIdentity,
                                      hidden: model.hiddenSessionIDs)
            }
        }
    }
}
