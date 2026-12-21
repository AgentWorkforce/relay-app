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
    static let starters = [
        ("Summarize today", suggestions[0]),
        ("Check other machines", "Summarize the other machines and their agent counts. Do not infer task status from counts."),
        ("Find overlaps", suggestions[3]),
    ]

    static func questions(empty: Bool, followUps: [String]) -> [(String, String)] {
        if empty { return starters }
        let next = followUps.isEmpty ? [suggestions[2], suggestions[1]] : followUps
        return next.prefix(3).map { ($0, $0) }
    }

    static let currentWork = "Current work"
    static let refresh = "Refresh"
    static let reading = "Reading your current work…"
    static let empty = "No current work yet. Skip groups your sessions into projects as your agents work."
    static let tryAgain = "Try again"
    static let notOnThisComputer = "That chat isn't on this computer."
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
    @State private var workspace = false

    var body: some View {
        let turns = panel.thread?.turns ?? []
        let ownsSpeech = panel.speechFeedbackIsCurrent(owner: model.readIdentity) && model.isCoreConnected
        VStack(alignment: .leading, spacing: zoom.scale(16)) {
            if turns.isEmpty {
                HStack(spacing: zoom.scale(10)) {
                    BrandMarkView(width: 28)
                    Text(HomeCopy.heading).zoomFont(size: 24, weight: .medium)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, zoom.scale(24)).padding(.bottom, zoom.scale(12))
            }
            ForEach(Array(turns.enumerated()), id: \.offset) { _, turn in
                SkipTurnRow(turn: SkipTurn(content: turn.role == "user" ? OrchestratorDraft.visible(turn.content) : turn.content, role: turn.role))
            }
            if !panel.isAsking && !panel.conversation.isOnCall && !panel.dictation.isOn {
                shortcuts(answer: turns.last?.role == "assistant" ? turns.last?.content : nil, empty: turns.isEmpty)
            }
            if panel.isAsking {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text("\(panel.providerName) is thinking…").zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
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
            composer
            Button("Ask workspace") { workspace = true }
                .sheet(isPresented: $workspace) { WorkspaceSkip(owner: model.readIdentity, initial: panel.draft).id(model.readIdentity) }
                .onChange(of: model.readIdentity) { workspace = false }
            Text("Using \(panel.providerName) on this computer")
                .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
        }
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
                            HStack(spacing: 6) {
                                Text(scope.title).lineLimit(1)
                                Button { panel.scopes.removeAll { $0.id == scope.id } } label: { Image(systemName: "xmark").zoomFont(size: 9) }
                                    .buttonStyle(.plain).accessibilityLabel("Remove \(scope.kind.lowercased()) \(scope.title)")
                            }.zoomFont(size: 12).zoomPadding(6).background(CloudTheme.muted, in: RoundedRectangle(cornerRadius: 5))
                        }
                    }
                }
            }
            TextField(HomeCopy.placeholder, text: ownedDraft, axis: .vertical)
                .textFieldStyle(.plain).zoomFont(size: 14).lineLimit(2...8)
                .accessibilityLabel("Ask Skip").focused($composerFocused)
            HStack(spacing: zoom.scale(8)) {
                let token = panel.contextSelectionToken
                OrchestratorContextButton(draft: $panel.draft, scopes: $panel.scopes)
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
        return VStack(alignment: .leading, spacing: 8) {
            ForEach(links.prefix(4), id: \.id) { row in
                Button {
                    guard owner == model.readIdentity, token == panel.contextSelectionToken,
                          !model.hiddenSessionIDs.contains(row.id),
                          let current = panel.visibleSessions(owner: owner).first(where: { $0.id == row.id }) else { return }
                    model.page = .sessions
                    model.selectedLocalSession = current
                } label: {
                    Label { Text(verbatim: row.title).lineLimit(2) } icon: { Image(systemName: "arrow.up.forward.app") }
                }
            }
            let waiting = model.ownerInbox.list.shown.filter { !OwnerInbox.isExpired($0) }.prefix(3)
            if !waiting.isEmpty {
                Text("Waiting for you").zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
                ForEach(waiting, id: \.requestId) { item in
                    Button {
                        guard owner == model.readIdentity,
                              let current = model.ownerInbox.list.item(item.requestId),
                              !OwnerInbox.isExpired(current) else { return }
                        if model.ownerInbox.list.open != item.requestId { model.ownerInbox.toggle(item.requestId) }
                        model.showOwnerInbox()
                    } label: {
                        Text(verbatim: [OwnerInbox.requester(item), OwnerInbox.requestedAt(item)]
                            .compactMap { $0 }.joined(separator: " · ")).lineLimit(1)
                    }
                }
            }
            Button("Open Inbox") { model.showOwnerInbox() }
            ForEach(Array(questions.enumerated()), id: \.offset) { _, item in
                Button {
                    guard owner == model.readIdentity, token == panel.contextSelectionToken,
                          panel.draft.isEmpty else { return }
                    if empty && item.0 == "Check other machines" {
                        let machines = model.machines.filter { $0.kind != .thisComputer }
                        let detail = machines.isEmpty ? "No other machines listed." : machines.prefix(60).map {
                            "\($0.name): \($0.count) agents on Relay"
                        }.joined(separator: "\n")
                        let scope = OrchestratorScope(kind: "Machines", title: "Other machines", reference: "workspace:other-machines")
                        guard panel.captureContext(reference: scope.reference, text: detail, token: token, owner: owner, sessionIDs: []) else { return }
                        if !panel.scopes.contains(scope) { panel.scopes.append(scope) }
                    }
                    panel.draft = item.1
                    send()
                } label: { Text(verbatim: item.0).multilineTextAlignment(.leading) }
                .disabled(!panel.draft.isEmpty)
            }
        }
        .buttonStyle(.link)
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
