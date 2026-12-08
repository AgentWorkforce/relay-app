import AppKit
import RelayDesktopCore
import SwiftUI

/// Home's words; `gtk/src/ui/home.rs` uses the same.
enum HomeCopy {
    static let heading = "Ask about your agents"
    static let placeholder = "Message Skip, or dictate with the microphone…"
    static let scope = "Your direct messages with Skip on Agent Relay: the same conversation in Skip and on your other devices."
    /// A stable build's placeholder and scope (`HomePageConversation`).
    static let pagePlaceholder = "Ask anything, or dictate with the microphone…"
    static let pageScope = "Skip answers from what Home shows: your current work, machines and live agents."
    static let dictate = "Dictate"
    static let send = "Send"
    static let turnOn = "Turn on Skip"
    static let off = "Skip is off. Turn it on to ask about your agents."
    static let loading = "Reading your conversation with Skip…"
    static let sending = "Sending…"
    static let awaitingReply = "Sent. Skip's reply shows here."
    static let unconfirmed = "Not confirmed: this may have reached Skip. Check the conversation before you send it again."
    static let sendAgain = "Edit and send again"
    static let dismiss = "Dismiss"
    static let onThisCall = "On calls with Skip"
    static let suggestionsTitle = "Suggestions"
    static let suggestions = [
        "What did the agents get done today?",
        "Where are agents stuck right now?",
        "What needs me next?",
        "Which agents are working on the same thing?",
    ]
    static let currentWork = "Current work"
    static let refresh = "Refresh"
    static let reading = "Reading your current work…"
    static let empty = "No current work yet. Skip groups your sessions into projects as your agents work."
    static let tryAgain = "Try again"
    static let notOnThisComputer = "That chat isn't on this computer."
}

/// The window's first page: the person's conversation with Skip, their
/// direct messages with it on Agent Relay, with dictation, and the current
/// work below it in place of a needs-you list.
struct HomePage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        let panel = model.skipPanel
        let home = BetaHome.thisBuild
        ScrollView {
            VStack(alignment: .leading, spacing: zoom.scale(28)) {
                // Beta features (`docs/beta-features.md`): a stable build asks
                // Skip about Home and has no Your work.
                switch home.conversation {
                case .skipDirectMessages:
                    HomeConversation(panel: panel, relay: model.relay, showsCallButton: home.showsCallButton)
                case .pageSummary:
                    HomePageConversation(panel: panel)
                }
                HomeCurrentWork()
                if home.showsYourWork {
                    HomePersonalWork()
                }
            }
            .padding(.horizontal, zoom.scale(28))
            .padding(.vertical, zoom.scale(36))
            .frame(maxWidth: zoom.scale(760))
            .frame(maxWidth: .infinity)
        }
        .background(CloudTheme.background)
        .task(id: model.workspaceID) {
            // Read now and every few minutes while Home is shown.
            while !Task.isCancelled {
                await model.refreshProjects()
                if BetaHome.thisBuild.showsYourWork { await model.refreshPersonalWork() }
                try? await Task.sleep(for: .seconds(180))
            }
        }
    }
}

/// The heading, the conversation with Skip and the composer. The relay
/// keeps the conversation: it is read when Home opens, kept current while
/// it shows, and marked read on every device once seen
/// (`RelayModel.showHomeConversation`).
private struct HomeConversation: View {
    @Bindable var panel: SkipPanelModel
    var relay: RelayModel
    /// `BetaHome.showsCallButton`.
    let showsCallButton: Bool
    @Environment(\.uiZoom) private var zoom
    @FocusState private var composerFocused: Bool

    var body: some View {
        let listed = panel.isEnabled ? relay.shownHistory(at: SkipDirect.endpoint)?.messages : nil
        let lines = listed.map { panel.direct.lines($0) } ?? []
        VStack(alignment: .leading, spacing: zoom.scale(16)) {
            if lines.isEmpty {
                HStack(spacing: zoom.scale(10)) {
                    SkipMark(size: zoom.scale(30))
                    Text(HomeCopy.heading).zoomFont(size: 24, weight: .semibold)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, zoom.scale(24))
            }
            ForEach(lines) { line in
                SkipTurnRow(turn: SkipTurn(content: line.text, role: line.mine ? "user" : "assistant"))
                lineNote(line)
            }
            if panel.isEnabled {
                if listed == nil, relay.conversationError == nil {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text(HomeCopy.loading).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    }
                } else if let listed, SkipDirect.awaitingReply(listed), !panel.direct.isSending {
                    Text(HomeCopy.awaitingReply).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
                if let error = relay.conversationError {
                    HStack(spacing: 10) {
                        Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                            .fixedSize(horizontal: false, vertical: true)
                        Button(HomeCopy.tryAgain) { Task { await relay.refreshConversation(SkipDirect.endpoint) } }
                            .buttonStyle(CloudControlStyle(flat: true, height: 26))
                    }
                }
                if let error = panel.directError {
                    Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            composer(listed)
            if panel.isEnabled, listed?.isEmpty == true, panel.direct.outgoing.isEmpty {
                suggestions
            }
            SkipCallStrip(call: panel.call)
                .clipShape(RoundedRectangle(cornerRadius: 10))
            callTranscript
        }
        // Read only while Skip is on.
        .onChange(of: panel.isEnabled, initial: true) { _, on in
            relay.showHomeConversation(on ? SkipDirect.endpoint : nil)
        }
        .onDisappear { relay.showHomeConversation(nil) }
        .onChange(of: listed?.map(\.id)) { if let listed { panel.readDirect(listed) } }
    }

    /// What became of a message the relay does not list yet.
    @ViewBuilder private func lineNote(_ line: SkipDirect.Line) -> some View {
        switch line.state {
        case .listed, .sent: EmptyView()
        case .sending:
            HStack(spacing: 6) {
                ProgressView().controlSize(.mini)
                Text(HomeCopy.sending).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
        case .unconfirmed:
            VStack(alignment: .trailing, spacing: 6) {
                Text(HomeCopy.unconfirmed).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                    .multilineTextAlignment(.trailing)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: zoom.scale(8)) {
                    Button(HomeCopy.dismiss) {
                        if let token = SkipDirect.token(of: line.id) { panel.dismissDirect(token) }
                    }
                    .buttonStyle(CloudControlStyle(flat: true, height: 26))
                    Button(HomeCopy.sendAgain) {
                        if let token = SkipDirect.token(of: line.id) { panel.retractDirect(token) }
                        composerFocused = true
                    }
                    .buttonStyle(CloudControlStyle(flat: true, height: 26))
                }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.leading, zoom.scale(28))
        }
    }

    /// What was said on calls with Skip since Home opened: a call asks
    /// about Home on Skip's page conversation, not in the direct messages,
    /// and its turns are kept only while the app runs.
    @ViewBuilder private var callTranscript: some View {
        let thread = panel.thread
        if let thread, !thread.turns.isEmpty || thread.asking {
            VStack(alignment: .leading, spacing: zoom.scale(10)) {
                Text(HomeCopy.onThisCall).zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
                ForEach(Array(thread.turns.enumerated()), id: \.offset) { _, turn in
                    SkipTurnRow(turn: turn)
                }
                if thread.asking {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text(SkipPanelCopy.thinking).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    }
                }
                if let error = thread.error {
                    Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private func composer(_ listed: [DirectMessage]?) -> some View {
        let canSend = panel.canSendDirect(listed: listed)
        return VStack(alignment: .leading, spacing: zoom.scale(8)) {
            VStack(alignment: .leading, spacing: zoom.scale(10)) {
                TextField(HomeCopy.placeholder, text: $panel.draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .zoomFont(size: 14)
                    .lineLimit(2...8)
                    .focused($composerFocused)
                    .onSubmit { send() }
                    .disabled(!panel.isEnabled)
                HStack(spacing: zoom.scale(8)) {
                    Spacer(minLength: 0)
                    Button { dictate() } label: {
                        Image(systemName: "mic").zoomFont(size: 14).zoomFrame(width: 30, height: 30)
                    }
                    .buttonStyle(NavButtonStyle(kind: .icon))
                    .help(HomeCopy.dictate)
                    .accessibilityLabel(HomeCopy.dictate)
                    .disabled(!panel.isEnabled)
                    if showsCallButton { callButton }
                    Button { send() } label: {
                        Image(systemName: "arrow.up").zoomFont(size: 13, weight: .semibold)
                            .zoomFrame(width: 30, height: 30)
                    }
                    .buttonStyle(NavButtonStyle(kind: .icon, isSelected: canSend))
                    .help(HomeCopy.send)
                    .accessibilityLabel(HomeCopy.send)
                    .disabled(!canSend)
                    .keyboardShortcut(.return, modifiers: .command)
                }
            }
            .padding(zoom.scale(14))
            .background(RoundedRectangle(cornerRadius: 12).fill(CloudTheme.card))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(composerFocused ? CloudTheme.primary : CloudTheme.input, lineWidth: 1))
            if panel.isEnabled {
                Text(HomeCopy.scope).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            } else {
                HStack(spacing: zoom.scale(10)) {
                    Text(panel.error ?? HomeCopy.off).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    Spacer(minLength: 0)
                    Button(HomeCopy.turnOn) { Task { await panel.setEnabled(true) } }
                        .buttonStyle(AgentRelayPrimaryButtonStyle())
                        .disabled(panel.isSettingPending || panel.state?.enabledByEnvironment == true)
                }
            }
        }
    }

    /// Calls Skip about Home, hangs up, or says why calling is unavailable.
    private var callButton: some View {
        let call = panel.call
        let label = call.isOnCall ? SkipVoiceCopy.hangUp : SkipVoiceCopy.call
        return Button { Task { call.isOnCall ? await call.end() : await call.start() } } label: {
            Image(systemName: call.isOnCall ? "phone.down.fill" : "phone")
                .zoomFont(size: 14).zoomFrame(width: 30, height: 30)
        }
        .buttonStyle(NavButtonStyle(kind: .icon, isSelected: call.isOnCall))
        .help(call.isOnCall ? label : (call.unavailable ?? label))
        .accessibilityLabel(label)
        .disabled(!call.isOnCall && (!panel.isEnabled || panel.page == nil || call.unavailable != nil))
    }

    private func send() {
        Task { await panel.sendDirect(relay: relay) }
    }

    /// macOS Dictation types into the focused composer: nothing is sent
    /// until the person presses Send, and the words never leave as audio.
    /// Dictated text is an ordinary message, never a voice request.
    private func dictate() {
        composerFocused = true
        DispatchQueue.main.async {
            NSApp.sendAction(Selector(("startDictation:")), to: nil, from: nil)
        }
    }

    /// Questions to start with, before the conversation has any: one goes
    /// into the composer, and nothing is sent until the person presses Send.
    private var suggestions: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(HomeCopy.suggestionsTitle).zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
            ForEach(HomeCopy.suggestions, id: \.self) { suggestion in
                SuggestionButton(text: suggestion) {
                    panel.draft = suggestion
                    composerFocused = true
                }
            }
        }
    }
}

/// Skip's projects: what each is, who is on it, and what needs the person.
private struct HomeCurrentWork: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @State private var refreshing = false

    var body: some View {
        let topics = model.workTopics
        VStack(alignment: .leading, spacing: zoom.scale(10)) {
            HStack(spacing: 8) {
                Text(HomeCopy.currentWork).zoomFont(size: 15, weight: .semibold)
                Spacer(minLength: 0)
                if refreshing || model.projects?.refreshing == true {
                    ProgressView().controlSize(.small)
                }
                Button(HomeCopy.refresh) {
                    refreshing = true
                    Task { await model.refreshProjects(refresh: true); refreshing = false }
                }
                .buttonStyle(CloudControlStyle(flat: true, height: 28))
                .disabled(refreshing)
            }
            if let headline = model.projects?.report?.briefing.headline, !headline.isEmpty {
                Text(headline).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if topics.isEmpty {
                Group {
                    if let error = model.projectsError {
                        HStack(spacing: 10) {
                            Text(error).foregroundStyle(CloudTheme.warning)
                            Button(HomeCopy.tryAgain) { Task { await model.refreshProjects() } }
                                .buttonStyle(CloudControlStyle(flat: true, height: 26))
                        }
                    } else if model.projects == nil {
                        HStack(spacing: 6) { ProgressView().controlSize(.mini); Text(HomeCopy.reading) }
                            .foregroundStyle(CloudTheme.secondary)
                    } else {
                        Text(HomeCopy.empty).foregroundStyle(CloudTheme.secondary)
                    }
                }
                .zoomFont(size: 12)
            } else {
                VStack(spacing: 0) {
                    ForEach(Array(topics.enumerated()), id: \.element.id) { index, topic in
                        if index > 0 { Divider().overlay(CloudTheme.border) }
                        WorkTopicRow(topic: topic)
                    }
                }
                .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.card))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10))
            }
        }
    }
}

/// Your work: the work groups attested as the person's, read-only and
/// always open, each session opening here only when it is on this
/// computer; every other session stays listed with why it does not open.
/// `gtk/src/ui/personal_work.rs` draws the same.
private struct HomePersonalWork: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @State private var missing: String?

    var body: some View {
        VStack(alignment: .leading, spacing: zoom.scale(10)) {
            Text(PersonalWorkCopy.title).zoomFont(size: 15, weight: .semibold)
            switch model.personalWork {
            case .reading:
                HStack(spacing: 6) { ProgressView().controlSize(.mini); Text(PersonalWorkCopy.reading) }
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            case .unavailableScope:
                note(PersonalWorkCopy.unavailableScope)
            case .unavailableRead:
                note(PersonalWorkCopy.unavailableRead)
            case .ok(let topics) where topics.isEmpty:
                note(PersonalWorkCopy.empty)
            case .ok(let topics):
                // Presence lapses at its expiry without another read.
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    VStack(spacing: 0) {
                        ForEach(Array(topics.enumerated()), id: \.element.id) { index, topic in
                            if index > 0 { Divider().overlay(CloudTheme.border) }
                            card(topic, now: context.date)
                        }
                    }
                    .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.card))
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                }
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func card(_ work: PersonalWorkTopic, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            WorkGroupTopicHeader(topic: work.topic, now: now)
            VStack(alignment: .leading, spacing: 2) {
                ForEach(work.sessions) { session in
                    let present = session.node.isPresent(at: now)
                    switch session.chat {
                    case .local(let row):
                        Button {
                            missing = model.openPersonalWorkSession(row: row) ? nil : "\(work.id)|\(session.id)"
                        } label: {
                            WorkGroupSessionLabel(
                                node: session.node, depth: session.depth, present: present,
                                note: missing == "\(work.id)|\(session.id)" ? HomeCopy.notOnThisComputer : nil)
                        }
                        .buttonStyle(NavButtonStyle(kind: .sidebar))
                    case .none:
                        WorkGroupSessionLabel(node: session.node, depth: session.depth, present: present,
                                              note: PersonalWorkCopy.ownerNotAttested)
                            .accessibilityElement(children: .combine)
                    }
                }
            }
            .zoomPadding(.horizontal, 14).zoomPadding(.bottom, 12)
        }
    }
}

/// One project, as the Topics list shows it: name and age, a summary line,
/// its agents, how many chats and how many need the person. Opens to its
/// chats.
struct WorkTopicRow: View {
    let topic: WorkTopic
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @State private var open = false
    @State private var missing: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { open.toggle() } label: { header }
                .buttonStyle(NavButtonStyle(kind: .sidebar))
                .accessibilityValue(open ? "Expanded" : "Collapsed")
            if open {
                VStack(alignment: .leading, spacing: 2) {
                    if let next = topic.next {
                        Label(next, systemImage: "arrow.turn.down.right")
                            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                            .zoomPadding(.bottom, 4)
                    }
                    ForEach(topic.sessions, id: \.key) { session in
                        Button {
                            missing = model.openProjectSession(session) ? nil : session.key
                        } label: { chatRow(session) }
                            .buttonStyle(NavButtonStyle(kind: .sidebar))
                    }
                }
                .zoomPadding(.horizontal, 14).zoomPadding(.bottom, 12)
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: zoom.scale(6)) {
            HStack(alignment: .firstTextBaseline) {
                Text(topic.name).zoomFont(size: 14, weight: .semibold).lineLimit(1).foregroundStyle(CloudTheme.foreground)
                Spacer(minLength: 8)
                Text(WorkTopic.age(of: topic.updatedAt)).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            }
            if !topic.summary.isEmpty {
                Text(topic.summary).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                    .lineLimit(2).multilineTextAlignment(.leading)
            }
            HStack(spacing: zoom.scale(6)) {
                HStack(spacing: zoom.scale(-4)) {
                    ForEach(topic.sources.prefix(4), id: \.self) { source in
                        AgentIconView(source: source, size: 18)
                    }
                }
                Text(topic.chatsText).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                Spacer(minLength: 0)
                if topic.needsYou > 0 {
                    Label("\(topic.needsYou)", systemImage: "exclamationmark.triangle")
                        .zoomFont(size: 12, weight: .medium)
                        .foregroundStyle(CloudTheme.warning)
                        .help("\(topic.needsYou) need you")
                        .accessibilityLabel("\(topic.needsYou) need you")
                }
            }
        }
        .zoomPadding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func chatRow(_ session: ProjectSession) -> some View {
        HStack(alignment: .top, spacing: 8) {
            AgentIconView(source: session.source, size: 16)
            VStack(alignment: .leading, spacing: 2) {
                Text(session.title).zoomFont(size: 12, weight: .medium).lineLimit(1).foregroundStyle(CloudTheme.foreground)
                Text(missing == session.key ? HomeCopy.notOnThisComputer : session.reason)
                    .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary).lineLimit(2)
            }
            Spacer(minLength: 4)
            if session.state == .needsYou {
                Image(systemName: "exclamationmark.triangle").zoomFont(size: 11).foregroundStyle(CloudTheme.warning)
            }
        }
        .zoomPadding(.vertical, 6).zoomPadding(.horizontal, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}
