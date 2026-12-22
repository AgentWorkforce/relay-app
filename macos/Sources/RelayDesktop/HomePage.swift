import AppKit
import RelayDesktopCore
import SwiftUI

/// Home's words; `gtk/src/ui/home.rs` uses the same.
enum HomeCopy {
    static let heading = "Ask about your agents"
    static let placeholder = "Ask anything, or type @ to point at a person, agent or session…"
    static let scope = "Uses Claude or Codex signed in on this computer."
    static let dictate = "Dictate"
    static let send = "Send"
    static let turnOn = "Turn on the Orchestrator"
    static let off = "The Orchestrator is off. Turn it on to ask about your agents."
    static let loading = "Reading your conversation with the Orchestrator…"
    static let sending = "Sending…"
    static let awaitingReply = "Sent. The Orchestrator's reply shows here."
    static let unconfirmed = "Not confirmed: this may have reached the Orchestrator. Check the conversation before you send it again."
    static let sendAgain = "Edit and send again"
    static let dismiss = "Dismiss"
    static let onThisCall = "On calls with the Orchestrator"
    static let suggestionsTitle = "Suggestions"
    /// The heading's lead-in and the words that rotate after it.
    static let headingLead = "Ask about your"
    static let headingWords = ["agents", "sessions", "tasks", "overlaps", "team", "spend"]
    static let addContext = "Add context"
    static let askAbout = "Ask about"
    static let openInbox = "Open Inbox"
    static let suggestions = [
        "What did my agents finish today?",
        "What did the agents get done this week?",
        "Where are agents stuck right now?",
        "Which agents ran into each other?",
        "What needs me next?",
    ]
    static let otherMachines = "What's running on my other machines?"
    static let otherMachinesPrompt = "Summarize the other machines and their agent counts. Do not infer task status from counts."
    /// What Skip can answer from this computer's sessions, tasks and
    /// machines; spend isn't offered because Skip is given no cost data.
    static let starters: [HomeQuestion] = [
        HomeQuestion(icon: "checkmark.circle", label: suggestions[0]),
        HomeQuestion(icon: "checklist", label: suggestions[1]),
        HomeQuestion(icon: "exclamationmark.circle", label: suggestions[2]),
        HomeQuestion(icon: "arrow.left.arrow.right", label: suggestions[3]),
        HomeQuestion(icon: "desktopcomputer", label: otherMachines, prompt: otherMachinesPrompt, otherMachines: true),
    ]

    static func questions(empty: Bool, followUps: [String]) -> [HomeQuestion] {
        if empty { return starters }
        let next = followUps.isEmpty ? [suggestions[4], suggestions[2]] : followUps
        return next.prefix(3).map { HomeQuestion(icon: "arrow.turn.down.right", label: $0) }
    }

    static let currentWork = "Current work"
    static let refresh = "Refresh"
    static let reading = "Reading your current work…"
    static let empty = "No current work yet. The Orchestrator groups your sessions into projects as your agents work."
    static let tryAgain = "Try again"
    static let notOnThisComputer = "That chat isn't on this computer."
}

/// A Suggestions row: what it says, and what it asks Skip.
struct HomeQuestion: Equatable {
    let icon: String
    let label: String
    var prompt: String
    /// Sends the other machines' agent counts with the question.
    var otherMachines = false

    init(icon: String, label: String, prompt: String? = nil, otherMachines: Bool = false) {
        self.icon = icon; self.label = label; self.prompt = prompt ?? label; self.otherMachines = otherMachines
    }
}

/// Local-provider conversation, only mounted after capability verification.
struct HomePage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @AppStorage(RunningNowLayout.openKey) private var runningNowOpen = true

    var body: some View {
        HStack(spacing: 0) {
            Group {
                if model.skipPanel.isEnabled {
                    GeometryReader { viewport in
                        ScrollView {
                            HomeConversation(panel: model.skipPanel)
                                .padding(.horizontal, zoom.scale(28))
                                .padding(.vertical, zoom.scale(36))
                                .frame(maxWidth: zoom.scale(696))
                                // Center short conversations; let longer ones grow and scroll.
                                .frame(maxWidth: .infinity, minHeight: viewport.size.height)
                        }
                    }
                } else {
                    Color.clear
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .overlay(alignment: .topTrailing) {
                if !runningNowOpen { RunningNowReopen(open: $runningNowOpen).zoomPadding(.top, 6).zoomPadding(.trailing, 10) }
            }
            if runningNowOpen { RunningNowPanel(open: $runningNowOpen) }
        }
        .background(CloudTheme.background)
    }
}

private struct HomeConversation: View {
    @Environment(AppModel.self) private var model
    @Bindable var panel: SkipPanelModel
    @Environment(\.uiZoom) private var zoom
    @FocusState private var composerFocused: Bool
    @State private var tray = AskTrayState()

    var body: some View {
        let turns = panel.thread?.turns ?? []
        let empty = turns.isEmpty
        let idle = !panel.isAsking && !panel.conversation.isOnCall && !panel.dictation.isOn
        let ownsSpeech = panel.speechFeedbackIsCurrent(owner: model.readIdentity) && model.isCoreConnected
        // Before anything is asked: the heading, the composer, then
        // Suggestions (or the + menu over them), as in the design. Once a
        // conversation starts, the composer stays last.
        VStack(alignment: .leading, spacing: zoom.scale(empty ? 24 : 16)) {
            if empty {
                HomeRotatingHeading()
                    .frame(maxWidth: .infinity)
                    .padding(.top, zoom.scale(24))
            }
            ForEach(Array(turns.enumerated()), id: \.offset) { index, turn in
                if index == turns.count - 1, turn.role == "assistant", let worked = panel.thread?.workedFor {
                    Text(OrchestratorTiming.workedFor(worked)).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        .accessibilityIdentifier("orchestrator-worked-for")
                }
                SkipTurnRow(turn: SkipTurn(content: turn.role == "user" ? OrchestratorDraft.visible(turn.content) : turn.content, role: turn.role))
            }
            if idle && !empty {
                shortcuts(answer: turns.last?.role == "assistant" ? turns.last?.content : nil, empty: false)
            }
            if tray.open && !empty {
                AskContextTray(tray: $tray, draft: $panel.draft, scopes: $panel.scopes)
            }
            if panel.isAsking {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    TimelineView(.periodic(from: .now, by: 1)) { clock in
                        let since = panel.thread?.askedAt.map { clock.date.timeIntervalSince($0) }
                        Text(since.map { "\(OrchestratorTiming.thinking) \(OrchestratorTiming.duration($0))" } ?? "\(panel.providerName) is thinking…")
                            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).monospacedDigit()
                    }
                }
            }
            if let error = panel.thread?.error {
                Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if ownsSpeech && panel.conversation.isOnCall {
                HStack(spacing: 8) {
                    Text(conversationStatus).zoomFont(size: 12)
                    if panel.conversation.phase == .thinking || panel.conversation.phase == .speaking {
                        Button("Interrupt") { panel.conversation.interrupt() }.buttonStyle(CloudControlStyle(flat: true))
                    }
                    Button("End conversation") { panel.conversation.end() }.buttonStyle(CloudControlStyle(flat: true))
                }
                if !panel.conversation.heard.isEmpty {
                    Text(panel.conversation.heard).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
                if !panel.conversation.partial.isEmpty {
                    Text(panel.conversation.partial).zoomFont(size: 13).textSelection(.enabled)
                }
            }
            if ownsSpeech && panel.dictation.isOn {
                Text(panel.dictation.phase == .authorizing ? "Waiting for microphone and on-device speech permission…" : "Dictating on this Mac. Recognized words enter the draft; press Send when ready.")
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                if !panel.dictation.heard.isEmpty { Text(panel.dictation.heard).zoomFont(size: 12) }
            }
            if ownsSpeech, let error = panel.conversation.error ?? panel.dictation.error {
                Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
            }
            VStack(alignment: .leading, spacing: zoom.scale(8)) {
                composer
                Text("Using \(panel.providerName) on this computer")
                    .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            }
            if empty && tray.open {
                AskContextTray(tray: $tray, draft: $panel.draft, scopes: $panel.scopes)
            } else if empty && idle {
                shortcuts(answer: nil, empty: true)
            }
        }
        .modifier(AskTrayDriver(tray: $tray, draft: panel.draft))
        .onChange(of: panel.scopes) { composerFocused = true }
        .task(id: panel.contextSelectionToken) {
            panel.dictation.refreshAvailability()
            while !Task.isCancelled {
                await panel.conversation.refreshAvailability(localReady: panel.isEnabled)
                try? await Task.sleep(for: .seconds(30))
            }
        }
        .onChange(of: model.readIdentity) { panel.conversation.end(); panel.dictation.cancel() }
        .onChange(of: model.isCoreConnected) { _, connected in
            if !connected { panel.conversation.end(); panel.dictation.cancel() }
        }
        .onDisappear { panel.conversation.end(); panel.dictation.cancel() }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: zoom.scale(10)) {
            if !panel.scopes.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(panel.scopes) { scope in
                            AskContextChip(scope: OrchestratorScopeView(kind: scope.kind, title: scope.title)) {
                                panel.scopes.removeAll { $0.id == scope.id }
                            }
                        }
                    }.zoomPadding(1)
                }
            }
            TextField(HomeCopy.placeholder, text: ownedDraft, axis: .vertical)
                .textFieldStyle(.plain).zoomFont(size: 14).lineLimit(2...8)
                .accessibilityLabel("Ask the Orchestrator").focused($composerFocused)
            HStack(spacing: zoom.scale(8)) {
                let token = panel.contextSelectionToken
                AskPlusButton(tray: $tray)
                Spacer(minLength: 0)
                Button { dictate(token: token) } label: {
                    Image(systemName: panel.dictation.isOn ? "mic.fill" : "mic").zoomFont(size: 14).zoomFrame(width: 30, height: 30)
                }
                .buttonStyle(ComposerVoiceButtonStyle(conversation: false))
                .help(panel.dictation.unavailable ?? "Dictate on this Mac; Send stays explicit.")
                .accessibilityLabel(panel.dictation.isOn ? "Stop dictation" : "Dictate")
                .disabled(panel.conversation.isOnCall || (!panel.dictation.isOn && !panel.dictation.canStart))
                Button { converse(token: token) } label: {
                    Image(systemName: "waveform").zoomFont(size: 14).zoomFrame(width: 30, height: 30)
                }
                .buttonStyle(ComposerVoiceButtonStyle(conversation: true))
                .help(panel.localConversationHelp)
                .accessibilityLabel(panel.conversation.isOnCall ? "End local conversation" : "Start local conversation")
                .disabled(panel.dictation.isOn || (!panel.conversation.isOnCall && !panel.canStartLocalConversation))
                Button { send() } label: {
                    Image(systemName: "arrow.up").zoomFont(size: 13, weight: .medium).zoomFrame(width: 30, height: 30)
                }
                .buttonStyle(NavButtonStyle(kind: .icon, isSelected: panel.canSendLocal))
                .help(HomeCopy.send).accessibilityLabel(HomeCopy.send)
                .disabled(!panel.canSendLocal).keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(zoom.scale(14))
        .zoomFrame(minHeight: 110)
        .background(RoundedRectangle(cornerRadius: 12).fill(CloudTheme.card))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(composerFocused ? CloudTheme.primary : CloudTheme.input, lineWidth: 1))
    }

    /// Edits from a retired field or dictation session cannot enter a new owner’s draft.
    private var ownedDraft: Binding<String> {
        let token = panel.contextSelectionToken
        return Binding(get: { panel.draft }, set: { value in
            guard panel.isEnabled, token == panel.contextSelectionToken else { return }
            panel.draft = value
        })
    }

    private func shortcuts(answer: String?, empty: Bool) -> some View {
        let owner = model.readIdentity
        let token = panel.contextSelectionToken
        let questions = HomeCopy.questions(empty: empty, followUps: panel.thread?.suggestions ?? [])
        let links = panel.visibleSessions(owner: owner).filter {
            !model.hiddenSessionIDs.contains($0.id) && answer?.contains("[id: \($0.id)]") == true
        }
        let row = AskRowStyle(trailing: "arrow.right", revealTrailing: true)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(links.prefix(4), id: \.id) { link in
                Button {
                    guard owner == model.readIdentity, token == panel.contextSelectionToken,
                          !model.hiddenSessionIDs.contains(link.id),
                          let current = panel.visibleSessions(owner: owner).first(where: { $0.id == link.id }) else { return }
                    model.page = .sessions
                    model.selectedLocalSession = current
                } label: { HomeSuggestionLabel(icon: "arrow.up.forward.app", text: link.title) }
                    .buttonStyle(row)
            }
            let waiting = model.ownerInbox.list.shown.filter { !OwnerInbox.isExpired($0) }.prefix(3)
            if !waiting.isEmpty {
                listTitle("Waiting for you")
                ForEach(waiting, id: \.requestId) { item in
                    Button {
                        guard owner == model.readIdentity,
                              let current = model.ownerInbox.list.item(item.requestId),
                              !OwnerInbox.isExpired(current) else { return }
                        if model.ownerInbox.list.open != item.requestId { model.ownerInbox.toggle(item.requestId) }
                        model.showOwnerInbox()
                    } label: {
                        HomeSuggestionLabel(icon: "person.crop.circle.badge.questionmark", text: [OwnerInbox.requester(item), OwnerInbox.requestedAt(item)]
                            .compactMap { $0 }.joined(separator: " · "))
                    }
                    .buttonStyle(row)
                }
            }
            // The heading is for the start page; follow-ups need none.
            if empty { listTitle(HomeCopy.suggestionsTitle) }
            ForEach(Array(questions.enumerated()), id: \.offset) { _, item in
                Button { ask(item, owner: owner, token: token) } label: { HomeSuggestionLabel(icon: item.icon, text: item.label) }
                    .buttonStyle(row)
                    .disabled(!panel.draft.isEmpty)
            }
            Button { model.showOwnerInbox() } label: { HomeSuggestionLabel(icon: "questionmark.bubble", text: HomeCopy.openInbox) }
                .buttonStyle(row)
        }
    }

    /// "Suggestions" and "Waiting for you": 12-point muted words over rows.
    private func listTitle(_ title: String) -> some View {
        Text(title).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
            .zoomPadding(.horizontal, 12).zoomPadding(.top, 8).zoomPadding(.bottom, 6)
            .accessibilityAddTraits(.isHeader)
    }

    /// A Suggestions row asks its question at once, as in the design, with
    /// any context already chosen; it never replaces a draft being typed.
    private func ask(_ item: HomeQuestion, owner: String, token: SkipPanelModel.ContextSelectionToken) {
        guard owner == model.readIdentity, token == panel.contextSelectionToken, panel.draft.isEmpty else { return }
        if item.otherMachines {
            let machines = model.machines.filter { $0.kind != .thisComputer }
            let detail = machines.isEmpty ? "No other machines listed." : machines.prefix(60).map {
                "\($0.name): \($0.count) agents on Relay"
            }.joined(separator: "\n")
            let scope = OrchestratorScope(kind: "Machines", title: "Other machines", reference: "workspace:other-machines")
            guard panel.captureContext(reference: scope.reference, text: detail, token: token, owner: owner, sessionIDs: []) else { return }
            if !panel.scopes.contains(scope) { panel.scopes.append(scope) }
        }
        tray = AskTrayState()
        panel.draft = item.prompt
        send()
    }

    private func send() {
        guard !panel.handleSessionNavigation(in: model) else { return }
        Task { await panel.sendLocal(taskTopics: model.workGroupTopics, taskOwner: model.readIdentity, hidden: model.hiddenSessionIDs) }
    }

    private var conversationStatus: String {
        switch panel.conversation.phase {
        case .idle: "Conversation ended"
        case .authorizing: "Waiting for microphone and on-device speech permission…"
        case .listening: "Listening on this Mac…"
        case .thinking: "Your local \(panel.providerName) is answering…"
        case .speaking: "Speaking on this Mac. Interrupt to say something else."
        }
    }

    private func dictate(token: SkipPanelModel.ContextSelectionToken) {
        guard token == panel.contextSelectionToken else { return }
        composerFocused = true
        if panel.dictation.isOn { panel.dictation.stop(); return }
        let owner = model.readIdentity
        Task { [weak model] in
            guard let model, token == panel.contextSelectionToken else { return }
            await panel.startLocalDictation(owner: owner, current: { [weak model] in
                model?.readIdentity == owner && model?.isCoreConnected == true
            })
        }
    }

    private func converse(token: SkipPanelModel.ContextSelectionToken) {
        guard token == panel.contextSelectionToken else { return }
        if panel.conversation.isOnCall { panel.conversation.end(); return }
        let owner = model.readIdentity
        Task { [weak model] in
            guard let model, token == panel.contextSelectionToken else { return }
            await panel.startLocalConversation(owner: owner, current: { [weak model] in
                model?.readIdentity == owner && model?.isCoreConnected == true
            }, taskTopics: { [weak model] in model?.workGroupTopics },
               hidden: { [weak model] in model?.hiddenSessionIDs ?? [] })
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
                Text(HomeCopy.currentWork).zoomFont(size: 15, weight: .medium)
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
            Text(PersonalWorkCopy.title).zoomFont(size: 15, weight: .medium)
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
                Text(topic.name).zoomFont(size: 14, weight: .medium).lineLimit(1).foregroundStyle(CloudTheme.foreground)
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

/// Distinct controls for typing with dictation and having a conversation.
private struct ComposerVoiceButtonStyle: ButtonStyle {
    let conversation: Bool
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(conversation ? Color.white : CloudTheme.secondary)
            .zoomFrame(width: 32, height: 32)
            .background(Circle().fill(conversation ? Color(red: 0.80, green: 0.23, blue: 0.25) : CloudTheme.muted))
            .overlay(Circle().strokeBorder(CloudTheme.border, lineWidth: conversation ? 0 : 1))
            .opacity(enabled ? (configuration.isPressed ? 0.75 : 1) : 0.4)
            .contentShape(Circle()).actionCursor()
    }
}
