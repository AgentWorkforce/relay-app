import SwiftUI
import RelayDesktopCore

/// The one state a row leads with. Shape and colour both carry it.
struct SessionAttentionGlyph: View {
    let attention: SessionAttention
    var size: CGFloat = 15

    static func color(_ attention: SessionAttention) -> Color {
        switch attention {
        case .needsYou: return CloudTheme.warning
        case .working: return CloudTheme.primary
        case .idle: return CloudTheme.secondary.opacity(0.6)
        case .finished: return CloudTheme.secondary.opacity(0.45)
        }
    }

    var body: some View {
        Image(systemName: attention.symbol)
            .zoomFont(size: size, weight: .medium)
            .foregroundStyle(Self.color(attention))
            .help(attention.title)
            .accessibilityLabel(attention.title)
    }
}

/// How many of a group's sessions are in each state.
struct SessionAttentionBadges: View {
    let counts: [SessionAttention: Int]

    var body: some View {
        HStack(spacing: 6) {
            ForEach(SessionAttention.allCases, id: \.self) { state in
                if let count = counts[state], count > 0 {
                    let color = SessionAttentionGlyph.color(state)
                    let loud = state == .needsYou || state == .working
                    Text("\(count) \(state.title.lowercased())")
                        .zoomFont(size: 11, weight: loud ? .medium : .regular)
                        .foregroundStyle(loud ? color : CloudTheme.secondary)
                        .zoomPadding(.horizontal, 7).zoomPadding(.vertical, 3)
                        .background((loud ? color : CloudTheme.secondary).opacity(0.1), in: RoundedRectangle(cornerRadius: 5))
                }
            }
        }
    }
}

/// Whether a session can take a message, as an icon that toggles it.
struct MessageAvailabilityIcon: View {
    let title: String
    let presence: RelayPresence
    let enabled: Bool
    let help: String
    let action: () -> Void

    private var color: Color {
        switch presence {
        case .online: return CloudTheme.success
        case .joining, .connecting: return CloudTheme.messageConnecting
        case .off, .offline, .leaving: return CloudTheme.secondary.opacity(0.45)
        }
    }

    var body: some View {
        Button(action: action) {
            Image(systemName: presence.isOn ? "bubble.left.and.bubble.right.fill" : "bubble.left.and.bubble.right")
                .zoomFont(size: 13, weight: .medium).foregroundStyle(color)
                .zoomFrame(width: 28, height: 28).contentShape(Rectangle())
        }
        .buttonStyle(HoverPlainButtonStyle(shape: RoundedRectangle(cornerRadius: 6)))
        .disabled(!enabled)
        .help(presence.messageStatus + ". " + help)
        .accessibilityLabel("Receive messages: \(title)")
        .accessibilityValue(presence.messageStatus)
    }
}

/// The focused session beside the list: what it is doing and how to reach it.
struct SessionDetailPane: View {
    @Environment(AppModel.self) private var model
    var relay: RelayModel
    let state: SessionRowState?
    let toggleRelay: (LocalSessionRow) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let state {
                content(state)
            } else {
                HStack {
                    Text("Select a session to see what it is doing.").foregroundStyle(CloudTheme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 8)
                    closeButton
                }.zoomPadding(16)
                Spacer(minLength: 0)
            }
        }
        .zoomFont(size: 12)
        .zoomFrame(width: 360).frame(maxHeight: .infinity, alignment: .top)
        .background(CloudTheme.sidebar)
        .overlay(alignment: .leading) { Rectangle().fill(CloudTheme.border).frame(width: 1) }
    }

    private var closeButton: some View {
        Button { model.showsSessionDetailPane = false } label: {
            Image(systemName: "xmark").zoomFont(size: 11, weight: .semibold).zoomFrame(width: 26, height: 26)
        }
        .buttonStyle(HoverPlainButtonStyle(shape: RoundedRectangle(cornerRadius: 5)))
        .foregroundStyle(CloudTheme.secondary)
        .help("Close details").accessibilityLabel("Close details")
    }

    @ViewBuilder private func content(_ state: SessionRowState) -> some View {
        let row = state.row
        let overview = relay.titleOverviews[row.id]
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .top, spacing: 8) {
                    Text(state.title).zoomFont(size: 15, weight: .semibold).foregroundStyle(CloudTheme.foreground)
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    Spacer(minLength: 8)
                    closeButton
                }
                HStack(spacing: 6) {
                    SessionAttentionGlyph(attention: state.attention, size: 13)
                    Text(state.attention.title).zoomFont(size: 12, weight: .medium)
                        .foregroundStyle(SessionAttentionGlyph.color(state.attention))
                    Text("·")
                    SessionTimestampCell(date: row.updatedAt)
                }.foregroundStyle(CloudTheme.secondary)
                if let summary = state.summary {
                    let urgent = state.attention == .needsYou
                    Text(summary).foregroundStyle(urgent ? CloudTheme.warning : CloudTheme.foreground)
                        .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                        .zoomPadding(10).frame(maxWidth: .infinity, alignment: .leading)
                        .background((urgent ? CloudTheme.warning : CloudTheme.secondary).opacity(0.1), in: RoundedRectangle(cornerRadius: 7))
                }
                if let overview, overview.hasBrief {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Summary").zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
                        Text(overview.description).foregroundStyle(CloudTheme.foreground)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                } else if overview?.status == .loading || overview?.pending == true {
                    Text("Loading summary…").foregroundStyle(CloudTheme.secondary)
                }
                VStack(alignment: .leading, spacing: 8) {
                    fact("Harness", AgentIconView.name(for: row.source))
                    if row.modelName != "—" { fact("Model", row.modelName) }
                    if row.reasoning != "—" { fact("Reasoning", row.reasoning) }
                    if !row.project.isEmpty { fact("Project", row.project) }
                    if let group = state.workGroup { fact("Work group", group) }
                    if let work = state.workState { fact("Skip says", Self.label(work)) }
                    if let agent = row.agentName { fact("Agent", "@" + agent) }
                }
                Divider().overlay(CloudTheme.border)
                HStack(spacing: 8) {
                    Text("Messages").foregroundStyle(CloudTheme.secondary)
                    Spacer(minLength: 8)
                    Text(state.presence.messageStatus).foregroundStyle(CloudTheme.foreground)
                    MessageAvailabilityIcon(title: row.title, presence: state.presence, enabled: state.canToggleRelay,
                        help: state.canToggleRelay ? state.presence.messageHelp : "Start this session in a supported harness to receive messages.",
                        action: { toggleRelay(row) })
                }
                HStack(spacing: 8) {
                    Text("Upload").foregroundStyle(CloudTheme.secondary)
                    Spacer(minLength: 8)
                    Text(state.stopping ? "Deleting…" : state.uploadState.label(for: state.upload)).foregroundStyle(CloudTheme.foreground)
                    SessionStatusCell(state: state.uploadState, stopping: state.stopping)
                }
                if let error = state.error {
                    Text(error).foregroundStyle(CloudTheme.warning).fixedSize(horizontal: false, vertical: true)
                }
                Button { model.selectedLocalSession = row } label: {
                    Text("Open session").frame(maxWidth: .infinity)
                }
                .buttonStyle(AgentRelayPrimaryButtonStyle(height: 32))
            }
            .zoomPadding(16)
        }
        // The Cloud brief is read for the focused session only.
        .task(id: row.id) { relay.preloadTitle(row) }
    }

    /// Skip's reading of the work, in the words the list uses.
    static func label(_ work: SkipWorkState) -> String {
        switch work {
        case .needsYou: return "Needs you"
        case .ready: return "Ready for you"
        case .working: return "Working"
        case .idle: return "Idle"
        case .done: return "Done"
        }
    }

    private func fact(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(label).foregroundStyle(CloudTheme.secondary).zoomFrame(width: 84, alignment: .leading)
            Text(value).foregroundStyle(CloudTheme.foreground).lineLimit(2).textSelection(.enabled)
            Spacer(minLength: 0)
        }
    }
}

/// What a person can do to one session from the table: its context menu.
struct SessionRowMenu: View {
    let state: SessionRowState
    let actions: SessionRowActions

    var body: some View {
        Menu("Open in") {
            Button("Agent Relay", action: actions.openSession ?? actions.open)
            if let upload = state.upload, upload.status == .uploaded {
                Button("Cloud") { actions.openInCloud(upload) }
            }
        }
        if let session = state.relaySession, state.canToggleRelay {
            Button(state.presence.isOn ? "Stop receiving messages" : "Receive messages", action: actions.toggleRelay)
                .help(session.live ? state.presence.messageHelp : "Start this session to receive messages.")
        }
        Divider()
        Button(state.hidden ? "Unhide in Agent Relay" : "Hide in Agent Relay") { actions.setHidden(!state.hidden) }
            .disabled(state.hiding)
            .help("Hides the row here. The session itself is not changed.")
        if let delete = actions.deleteFromCloud {
            Button("Delete cloud copy…", role: .destructive, action: delete)
        }
    }
}
