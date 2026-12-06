import AppKit
import RelayDesktopCore
import SwiftUI

/// Home's words; `gtk/src/ui/home.rs` uses the same.
enum HomeCopy {
    static let heading = "Ask about your agents"
    static let placeholder = "Ask anything, or dictate with the microphone…"
    static let scope = "Skip answers from what Home shows: your current work, machines and live agents."
    static let dictate = "Dictate"
    static let send = "Send"
    static let turnOn = "Turn on Skip"
    static let off = "Skip is off. Turn it on to ask about your agents."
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

/// The window's first page: Skip's chat about everything the person's
/// agents are doing, with dictation, and the current work below it in
/// place of a needs-you list.
struct HomePage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        let panel = model.skipPanel
        ScrollView {
            VStack(alignment: .leading, spacing: zoom.scale(28)) {
                HomeConversation(panel: panel)
                HomeCurrentWork()
                HomePersonalWork()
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
                await model.refreshPersonalWork()
                try? await Task.sleep(for: .seconds(180))
            }
        }
    }
}

/// The heading, Skip's answers and the composer.
private struct HomeConversation: View {
    @Bindable var panel: SkipPanelModel
    @Environment(\.uiZoom) private var zoom
    @FocusState private var composerFocused: Bool

    var body: some View {
        let thread = panel.thread
        let turns = thread?.turns ?? []
        VStack(alignment: .leading, spacing: zoom.scale(16)) {
            if turns.isEmpty {
                HStack(spacing: zoom.scale(10)) {
                    SkipMark(size: zoom.scale(30))
                    Text(HomeCopy.heading).zoomFont(size: 24, weight: .semibold)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, zoom.scale(24))
            }
            if let summary = thread?.summary, panel.isEnabled {
                ChatMarkdownView(SkipReply.visibleText(summary), conversation: true)
                    .textSelection(.enabled)
                    .padding(zoom.scale(14))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.card))
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: 1))
            }
            ForEach(Array(turns.enumerated()), id: \.offset) { _, turn in
                SkipTurnRow(turn: turn)
            }
            if thread?.asking == true {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text(SkipPanelCopy.thinking).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
            }
            if let error = thread?.error {
                Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
            }
            composer
            SkipCallStrip(call: panel.call)
                .clipShape(RoundedRectangle(cornerRadius: 10))
            if panel.isEnabled, thread?.asking != true {
                suggestions(thread)
            }
        }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: zoom.scale(8)) {
            VStack(alignment: .leading, spacing: zoom.scale(10)) {
                TextField(HomeCopy.placeholder, text: $panel.draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .zoomFont(size: 14)
                    .lineLimit(2...8)
                    .focused($composerFocused)
                    .onSubmit { Task { await panel.ask() } }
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
                    callButton
                    Button { Task { await panel.ask() } } label: {
                        Image(systemName: "arrow.up").zoomFont(size: 13, weight: .semibold)
                            .zoomFrame(width: 30, height: 30)
                    }
                    .buttonStyle(NavButtonStyle(kind: .icon, isSelected: panel.canAsk))
                    .help(HomeCopy.send)
                    .accessibilityLabel(HomeCopy.send)
                    .disabled(!panel.canAsk)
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

    /// macOS Dictation types into the focused composer: nothing is sent
    /// until the person presses Send, and the words never leave as audio.
    private func dictate() {
        composerFocused = true
        DispatchQueue.main.async {
            NSApp.sendAction(Selector(("startDictation:")), to: nil, from: nil)
        }
    }

    @ViewBuilder private func suggestions(_ thread: SkipPageThread?) -> some View {
        let shown = thread.map { $0.suggestions.isEmpty && $0.turns.isEmpty ? HomeCopy.suggestions : $0.suggestions }
            ?? HomeCopy.suggestions
        if !shown.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text(HomeCopy.suggestionsTitle).zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
                ForEach(shown, id: \.self) { suggestion in
                    SuggestionButton(text: suggestion) { Task { await panel.ask(suggestion) } }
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
