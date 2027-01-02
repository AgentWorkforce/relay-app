import SwiftUI
import UserNotifications
import UniformTypeIdentifiers

private enum WorkspacePage: String, CaseIterable, Identifiable {
    case agents = "Agents"
    case messages = "Messages"
    var id: String { rawValue }
    var symbol: String {
        switch self {
        case .agents: "person.2"
        case .messages: "bubble.left.and.bubble.right"
        }
    }
}

private enum ChatTimestamps {
    static func time(_ date: Date) -> String {
        date.formatted(.dateTime.hour().minute())
    }

    static func divider(_ date: Date) -> String {
        let time = date.formatted(.dateTime.hour().minute())
        let calendar = Calendar.current
        if calendar.isDateInToday(date) { return "Today  \(time)" }
        if calendar.isDateInYesterday(date) { return "Yesterday  \(time)" }
        let day = calendar.isDate(date, equalTo: .now, toGranularity: .year)
            ? date.formatted(.dateTime.month(.abbreviated).day())
            : date.formatted(.dateTime.month(.abbreviated).day().year())
        return "\(day)  \(time)"
    }

    static func startsGroup(_ message: RelayMessage, after previous: RelayMessage?) -> Bool {
        startsGroup(at: message.createdAt, after: previous?.createdAt)
    }

    static func startsGroup(at date: Date?, after previousDate: Date?) -> Bool {
        guard let date else { return false }
        guard let previousDate else { return true }
        return !Calendar.current.isDate(date, inSameDayAs: previousDate)
            || date.timeIntervalSince(previousDate) >= 15 * 60
            || date < previousDate
    }
}

private struct SavedSpawnProject: Codable, Identifiable, Hashable {
    let id: String
    let node: String
    let name: String
    let path: String
}

enum ChatLinks {
    static let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)

    static func render(_ value: String) -> AttributedString {
        guard let detector else { return AttributedString(value) }
        let source = value as NSString
        let matches = detector.matches(in: value, range: NSRange(location: 0, length: source.length))
        var result = AttributedString()
        var cursor = 0
        for match in matches {
            guard let url = match.url,
                  ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
                  match.range.location >= cursor else { continue }
            result += AttributedString(source.substring(with: NSRange(
                location: cursor, length: match.range.location - cursor)))
            var linked = AttributedString(source.substring(with: match.range))
            linked.link = url
            result += linked
            cursor = NSMaxRange(match.range)
        }
        if cursor < source.length {
            result += AttributedString(source.substring(from: cursor))
        }
        return result
    }
}

struct RelayWorkspaceView: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @StateObject private var client = RelayClient()
    /// Cloud's sign-in and approval page, shown in the app.
    @StateObject private var webSignIn = CloudWebSignIn()
    @State private var showAccountDeletion = false
    @State private var page: WorkspacePage = .agents
    @State private var alphaPage: AlphaPage = .orchestrator
    @StateObject private var orchestrator = OrchestratorConversation()
    @State private var alphaChatID = UUID()
    @State private var alphaVoicePicker = false
    @State private var selected: RelayAgent?
    @State private var phonePath: [MobileConversationRoute] = []
    @State private var search = ""
    @State private var machineFilter = ""
    @State private var showAll = false
    @State private var showHidden = false
    @State private var messageDraft = ""
    @FocusState private var messageFocused: Bool
    @FocusState private var sidebarSearchFocused: Bool
    @FocusState private var phoneSearchFocused: Bool
    @FocusState private var commandFocused: Bool
    @State private var outgoing = OutgoingMessages()
    @State private var messageThread: MessageThreadPresentation?
    /// The answer to a question Relaycast accepted, by "<chat id>|<ref>": its
    /// first tap's time and its identity. Kept after the answer's bubble
    /// leaves, so a card whose answer history has not shown yet never offers
    /// a second send.
    @State private var acceptedQuestionAnswers: [String: RelayQuestionState.AcceptedAnswer] = [:]
    @State private var uploadedAttachments: [RelayAttachment] = []
    @State private var showFileImporter = false
    @State private var attachmentUploadTask: Task<Void, Never>?
    @State private var attachmentUploadState = AttachmentUploadState()
    @State private var pinnedAgentIDs: Set<String> = []
    @State private var sidebarCollapsed = WorkspaceSidebarLayout.storedCollapsed()
    @GestureState private var revealedTimeWidth: CGFloat = 0
    /// Whether the end of the open chat is on screen; new session events
    /// scroll it only then, so reading older activity is not interrupted.
    @State private var chatPosition = ChatScrollPosition()
    @State private var sessionLogScroll = SessionLogScrollPosition()
    /// The row to keep in place while an older session page loads.
    @State private var olderPageAnchor: OlderPageAnchor?
    @State private var collapsedOverviewIDs: Set<String> = []
    @State private var alphaSummaryAgent: RelayAgent?
    @State private var diagnosticAgent: RelayAgent?
    @State private var commandDraft = ""
    @State private var newRecipient = ""
    @State private var showCompose = false
    @State private var showSpawn = false
    @State private var spawnNodeName = ""
    @State private var spawnHarness = ""
    @State private var spawnName = ""
    @State private var spawnTask = ""
    @State private var spawnProjectID = ""
    @State private var savedSpawnProjects: [SavedSpawnProject] = []
    @State private var addingSpawnProject = false
    @State private var newProjectName = ""
    @State private var newProjectPath = ""
    @State private var spawning = false
    @State private var spawnAccepted = false
    @State private var spawnNotice: String?
    @State private var releaseCandidate: RelayAgent?
    @State private var releasingAgent = false
    @State private var forkSource: RelayAgent?
    @State private var forkName = ""
    @State private var forkTask = ""
    @State private var forking = false
    @State private var forkAccepted = false
    @State private var forkNotice: String?
    @State private var showSettings = false
    @State private var showSummarySearch = false
    @State private var showScreenHistory = false
    @ObservedObject private var voiceCalls = VoiceCallService.shared
    private var accent: Color {
        colorScheme == .dark ? Color(red: 0.48, green: 0.69, blue: 1.0)
                             : Color(red: 0.19, green: 0.42, blue: 0.80)
    }

    // The body is split into stages so the Release build type-checks it in
    // reasonable time; one long modifier chain made the archive fail.
    var body: some View {
        observedWorkspace
        #if DEBUG
        .overlay(alignment: .topLeading) {
            if RelayUITestFixture.enabled { RelayUITestReadPostsProbe() }
            if NativeFullSessionFixture.enabled {
                Text(client.nativeFullSessionReceipt).font(.caption2).allowsHitTesting(false)
                    .accessibilityIdentifier("Native session bootstrap")
            }
        }
        #endif
        .alert("Agent Relay", isPresented: Binding(get: { client.error != nil }, set: { if !$0 { client.error = nil } })) {
            Button("OK", role: .cancel) { client.error = nil }
        } message: { Text(client.error ?? "") }
        .sheet(isPresented: $showSettings) { settings }
        .sheet(isPresented: $showSummarySearch) {
            SessionSummarySearchView(client: client, avatar: { avatar($0, size: 38) }) {
                openSummarySearchResult($0)
            }
            .presentationDetents([.medium, .large])
        }
        .sheet(item: $messageThread) { MessageThreadView(client: client, presentation: $0) }
        .sheet(isPresented: $showCompose) { compose() }
        .sheet(isPresented: $alphaVoicePicker) { alphaVoiceAgents }
        .sheet(isPresented: $showSpawn) { spawnSheet }
        .sheet(item: $forkSource) { forkSheet($0) }
        .sheet(isPresented: $showScreenHistory) { screenHistoryView }
        .sheet(item: $alphaSummaryAgent) { agent in
            NavigationStack {
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        Text(agent.name).font(.headline)
                        if !agent.machine.isEmpty { Text("Runs on \(agent.machine)").font(.subheadline).foregroundStyle(.secondary) }
                        summaryCard(for: agent)
                    }.padding(16)
                }
                    .background(RelaySurface.background)
                    .navigationTitle("Summary").navigationBarTitleDisplayMode(.inline)
                    .toolbar { Button("Done") { alphaSummaryAgent = nil } }
            }.preferredColorScheme(.dark)
        }
        .sheet(item: $diagnosticAgent) { agent in
            ObservingContent(object: client) {
                SessionEventsDiagnosticView(diagnostic: client.sessionEventDiagnostics[agent.sessionID]
                    ?? SessionEventsDiagnostic(workspaceID: client.cloudWorkspaceID, sessionID: agent.sessionID))
            }
        }
        .sheet(isPresented: $voiceCalls.screenPresented, onDismiss: { voiceCalls.screenClosed() }) {
            if let call = voiceCalls.current { VoiceCallView(call: call) }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // A call that ended while its screen was closed keeps the bar, showing why, until dismissed.
            if let call = voiceCalls.current,
               VoiceCallBarPolicy.shows(ended: call.phase == .ended, screenPresented: voiceCalls.screenPresented, paired: client.paired,
                                        endedWhileHidden: voiceCalls.endedWhileHidden) {
                VoiceCallBar(call: call, open: { voiceCalls.screenPresented = true }, dismiss: { voiceCalls.dismissEnded() })
            }
        }
        .confirmationDialog("Release \(releaseCandidate?.name ?? "agent")?", isPresented: Binding(
            get: { releaseCandidate != nil }, set: { if !$0 { releaseCandidate = nil } }
        ), titleVisibility: .visible) {
            Button("Release agent", role: .destructive) {
                guard let target = releaseCandidate else { return }
                releaseCandidate = nil
                releasingAgent = true
                Task {
                    let released = await client.releaseAgent(target)
                    releasingAgent = false
                    if released {
                        switchPage(.agents)
                        search = target.name
                    }
                }
            }
            Button("Cancel", role: .cancel) { releaseCandidate = nil }
        } message: {
            Text("This stops the running agent on \(releaseCandidate?.node ?? "its machine").")
        }
    }
    /// Signed-in workspace or sign-in, with its refresh loop and lifecycle.
    private var lifecycleWorkspace: some View {
        Group {
            if client.paired {
                #if RELAY_STAGING
                alphaWorkspace
                #else
                workspace
                #endif
            } else {
                signIn
            }
        }
        .task {
            client.sceneChanged(foreground: scenePhase != .background)
            let firstLoad = StartupTrace.begin("checkConnection")
            #if DEBUG
            if NativeFullSessionFixture.enabled { await client.beginSignIn() }
            else { await client.checkConnection() }
            #else
            await client.checkConnection()
            #endif
            StartupTrace.end(firstLoad)
            Task { await client.resumePendingSignIn() }
            if client.paired { await requestNotifications() }
            if let id = RelayPushState.shared.pendingConversationID { await openNotificationConversation(id) }
            if RelayPushState.shared.pendingChannelName != nil { consumePendingChannelNotification() }
            consumePendingOwnerInboxNotification()
            while !Task.isCancelled {
                // Reconcile presence as well as messages: saved DM threads do
                // not tell us whether their peer is still on the relay.
                try? await Task.sleep(for: .seconds(30))
                if Task.isCancelled { break }
                await client.refresh()
                client.refreshRowSummaries()
                // A channel's history is read when it opens, when the app
                // returns to the foreground and when its push arrives; the
                // presence refresh never re-reads it.
                if let selected, selected.source != .channel, client.attachedID == nil {
                    await client.loadHistory(for: selected)
                }
                if let selected, client.summaries[selected.sessionID]?.pending == true {
                    await client.loadSummary(for: selected)
                }
                if let token = RelayPushState.shared.token { await client.registerPushToken(token) }
            }
        }
        .onAppear {
            loadPinnedAgents()
            sidebarCollapsed = WorkspaceSidebarLayout.storedCollapsed()
        }
        .onChange(of: page) { _, _ in
            discardStagedAttachments()
            loadPinnedAgents()
        }
        .onChange(of: client.cloudWorkspaceID) { _, _ in loadPinnedAgents(); diagnosticAgent = nil }
        .onChange(of: client.canLoadSummaries) { _, _ in client.refreshRowSummaries() }
        .onChange(of: client.cloudWorkspaceID) { _, _ in
            orchestrator.reset()
            alphaChatID = UUID()
        }
        .onChange(of: client.sessionGeneration) { _, _ in
            // Drafts, uploads and unsent bubbles belong to the account that
            // made them; never carry them into the next one.
            discardStagedAttachments()
            diagnosticAgent = nil
            showFileImporter = false
            outgoing.removeAll()
            acceptedQuestionAnswers = [:]
            messageDraft = ""
            selected = nil
            phonePath = []
            alphaPage = .orchestrator
            orchestrator.reset()
            alphaChatID = UUID()
            client.selectConversation(nil)
            // A channel name is only meaningful in the workspace it came from.
            RelayPushState.shared.pendingChannelName = nil
        }
        .onChange(of: client.paired) { _, paired in
            if paired {
                Task { await requestNotifications() }
            } else {
                RelayPushState.shared.pendingOwnerInbox = false
                selected = nil
                phonePath = []
                messageDraft = ""
                showAll = false
                showHidden = false
                showSummarySearch = false
            }
        }
        .onChange(of: scenePhase) { _, phase in
            // Requests that were in flight when iOS suspended the app fail on
            // the way back; this keeps them from being reported.
            client.sceneChanged(foreground: phase != .background)
            if phase == .active {
                Task {
                    await client.resumePendingSignIn()
                    await client.refresh()
                    if let selected, selected.source == .channel, client.attachedID == nil {
                        await client.loadHistory(for: selected)
                    }
                }
            }
        }
    }
    /// Keeps the selection, calls and sign-in page in step with the client.
    private var clientObservedWorkspace: some View {
        lifecycleWorkspace
        .onChange(of: client.hiddenConversationIDs) { _, hidden in
            if hidden.isEmpty { showHidden = false }
            if !showHidden, let current = selected, hidden.contains(current.id) {
                selected = nil
                client.selectConversation(nil)
            }
        }
        .onChange(of: client.conversations) { _, conversations in
            reconcileSelection(in: conversations, source: .conversation)
            presentPendingNotificationConversation()
        }
        // A bubble leaves once the open conversation's history shows its
        // message. This view always observes the client, so that does not
        // wait for the chat view, pushed or not, to be built again.
        .onChange(of: client.messages.map(\.id)) { _, _ in
            #if DEBUG
            QuestionCardFixture.note("onChange(messages) selected=\(selected?.id ?? "nil") before=[\(outgoing.all.map(QuestionCardFixture.describe).joined(separator: ", "))] history=[\(historyRows.map(\.id).joined(separator: ", "))]")
            #endif
            if let selected { outgoing.reconcile(agentID: selected.id, with: historyRows) }
            #if DEBUG
            QuestionCardFixture.note("onChange(messages) after=[\(outgoing.all.map(QuestionCardFixture.describe).joined(separator: ", "))]")
            #endif
        }
        .onChange(of: client.channels) { _, channels in
            reconcileSelection(in: channels, source: .channel)
        }
        .onChange(of: client.relayAgents.filter { showAll || $0.isHuman || $0.isReachable() }) { _, agents in
            reconcileSelection(in: agents, source: .relay)
        }
        .onChange(of: client.cloudWorkspaceID) { _, _ in
            orchestrator.reset()
            alphaChatID = UUID()
        }
        .onChange(of: client.sessionGeneration) { _, _ in
            // A call can't continue under a different account or workspace. A
            // workspace switch keeps the ended call for the bar to say why; a
            // sign-out forgets it once pairing drops (below).
            voiceCalls.endCurrent(.signedOut, keepReason: client.paired && !client.signingOut)
            VoiceCallSnapshot.clear(.standard)
        }
        .onChange(of: client.paired) { _, paired in
            // Nothing of a call is kept over the sign-in screen.
            if !paired { voiceCalls.endCurrent(.signedOut) }
        }
        .onChange(of: client.verificationURL) { _, url in
            // The device grant finished, failed, expired or was replaced, or
            // the person signed out: the approval page has nothing left to do.
            if webSignIn.openURL != nil, webSignIn.openURL != url { webSignIn.close() }
        }
        .onChange(of: client.signInFailures) { _, _ in
            // Polling stopped with an error (a server error, say) and left the
            // link in place: close the page so the failure shows.
            webSignIn.close()
        }
        .onChange(of: client.relayAgents.map(\.id)) { _, _ in
            // Rejoin a call that was active before the app was relaunched.
            voiceCalls.rejoinIfNeeded(client: client, roster: client.relayAgents + client.conversations)
        }
    }
    /// Answers notifications and pushes, and tracks the open channel.
    private var observedWorkspace: some View {
        clientObservedWorkspace
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in
            // Reports a GPT-Live session left unreported while the app was in the background.
            Task { await VoiceCallService.reportLeftoverUsage(client: client) }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.tokenDidChange)) { event in
            if let token = event.object as? String { Task { await client.registerPushToken(token) } }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.openConversation)) { event in
            if let id = event.object as? String { Task { await openNotificationConversation(id) } }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.openOwnerInbox)) { _ in
            consumePendingOwnerInboxNotification()
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.messageArrived)) { event in
            if let id = event.object as? String { Task { await refreshForPush(conversationID: id) } }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.openChannel)) { event in
            if event.object is String { consumePendingChannelNotification() }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.channelMessageArrived)) { event in
            guard let name = event.object as? String, let selected, selected.source == .channel,
                  selected.name == name, client.attachedID == nil else { return }
            Task { await client.loadHistory(for: selected, reportsErrors: false) }
        }
        .onChange(of: selected) { _, current in
            // Lets a push for the open channel refresh it without a banner.
            RelayPushState.shared.openChannelName = current?.source == .channel ? current?.name : nil
        }
    }

    private func reconcileSelection(in agents: [RelayAgent], source: RelayAgent.Source) {
        guard let current = selected, current.source == source else { return }
        guard let updated = current.rosterMatch(in: agents) else {
            selected = nil
            phonePath = []
            client.selectConversation(nil)
            discardStagedAttachments()
            return
        }
        // A chat composed before the roster arrived keeps its existing ID,
        // so uploads and pending messages continue to belong to that chat.
        guard updated.id == current.id, updated != current else { return }
        selected = updated
        // Navigation keeps its original value: heartbeat metadata must not
        // replace the destination and run its draft/terminal cleanup.
    }

    private func requestNotifications() async {
        #if DEBUG
        if NativeFullSessionFixture.enabled { return }
        #endif
        let authorized = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        if authorized {
            UIApplication.shared.registerForRemoteNotifications()
            if let token = RelayPushState.shared.token { await client.registerPushToken(token) }
        }
    }

    private func consumePendingOwnerInboxNotification() {
        #if RELAY_STAGING
        guard RelayPushState.shared.takePendingOwnerInbox(signedIn: client.paired) else { return }
        // Always read the canonical Inbox in the current signed-in workspace.
        // The payload cannot select a workspace, prepare or confirm a decision.
        alphaNavigate(.inbox)
        #endif
    }

    private func openNotificationConversation(_ id: String) async {
        guard client.paired else { return }
        RelayPushState.shared.pendingConversationID = id
        await client.refresh()
        presentPendingNotificationConversation()
    }

    private func presentPendingNotificationConversation() {
        guard client.paired,
              let agent = RelayPushState.shared.takePendingConversation(resolve: client.agent(forConversationID:)) else { return }
        page = .messages
        alphaPage = .sessions
        selected = agent
        messageDraft = ""
        discardStagedAttachments()
        messageFocused = false
        client.selectConversation(agent)
        phonePath = [MobileConversationRoute(agent: agent)]
        Task { await client.loadHistory(for: agent) }
    }

    /// Channels have no screen on iOS (the Channels tab was removed as too
    /// noisy), so a tapped channel notification opens the app and nothing
    /// more; the pending name is consumed so it never waits for a list that
    /// no longer loads.
    private func consumePendingChannelNotification() {
        RelayPushState.shared.pendingChannelName = nil
    }

    private func refreshForPush(conversationID: String) async {
        guard client.paired else { return }
        await client.pollMessages()
        guard let selected,
              client.attachedID == nil,
              client.agent(forConversationID: conversationID)?.id == selected.id else { return }
        await client.loadHistory(for: selected)
    }

    #if RELAY_STAGING
    private var alphaWorkspace: some View {
        // Register root selection here, before the Inbox's escaping content
        // closure, so its async updates cannot replay an earlier destination.
        let destination = alphaPage
        let chatID = alphaChatID
        return AlphaInboxHost(client: client) { inbox in
            AlphaShell(client: client, page: $alphaPage,
                       inboxCount: inbox.waiting.count,
                       sessionsCount: client.relayAgents.filter { client.rowModel(for: $0).status == .waiting }.count,
                       recent: client.conversations.filter { !client.hiddenConversationIDs.contains($0.id) },
                       navigate: alphaNavigate, openConversation: alphaOpenConversation,
                       newChat: alphaNewChat,
                       search: { showSummarySearch = true }, sessionHeader: alphaSessionHeader) {
                if destination == .settings {
                    // Settings owns sheets, not conversation pushes. Keeping
                    // its scroll view outside the chat NavigationStack avoids
                    // a second navigation inset under the Alpha header.
                    settingsContent
                } else {
                    NavigationStack(path: $phonePath) {
                        alphaRoot(destination: destination, chatID: chatID, inbox: inbox)
                            .navigationDestination(for: MobileConversationRoute.self) { route in
                                ObservingContent(object: client) { phoneConversation(route) }
                            }
                    }
                    .onChange(of: phonePath) { _, path in
                        if path.isEmpty {
                            selected = nil
                            discardStagedAttachments()
                            client.selectConversation(nil)
                        }
                    }
                }
            }
        // Not `approvalScope`: that changes whenever the access token renews, and a new Inbox
        // would forget a decision that is still on its way.
        }.id(client.approvalOwner)
            .task {
                #if DEBUG
                if OwnerApprovalFixture.enabled, ProcessInfo.processInfo.arguments.contains("-RelayUITestOwnerPush"),
                   let hint = OwnerInboxPush(["owner_inbox": ["version": 1, "notification_id": "fixture-notification"]]) {
                    _ = RelayPushState.shared.receiveOwnerInboxPush(hint, tapped: true)
                }
                #endif
                consumePendingOwnerInboxNotification()
            }
    }
    private var alphaSessionHeader: AnyView? {
        guard let route = phonePath.last else { return nil }
        let agent = selected?.id == route.id ? selected ?? route.agent : route.agent
        guard client.usesAgentSessionLog(for: agent) else { return nil }
        return AnyView(HStack(spacing: 8) {
            Button {
                phonePath.removeLast()
            } label: {
                Image(systemName: "chevron.left").font(.system(size: 19, weight: .medium)).frame(width: 44, height: 44)
            }.accessibilityLabel("Back to Sessions")
            alphaSessionTitle(agent).frame(maxWidth: .infinity)
            alphaSessionActions(agent).frame(width: 44, height: 44)
        }.buttonStyle(.plain))
    }

    @ViewBuilder private func alphaRoot(destination: AlphaPage, chatID: UUID, inbox: OwnerApprovalInbox) -> some View {
        switch destination {
        case .orchestrator:
            AlphaOrchestratorView(client: client, conversation: orchestrator, openConversation: alphaOpenConversation,
                                  ask: alphaAsk, add: openSpawn,
                                  microphone: { alphaVoicePicker = true })
                .id(chatID)
        case .inbox:
            OwnerApprovalInboxView(inbox: inbox, routes: OwnerWhyRoutes(
                agents: client.relayAgents + client.conversations + client.fleetAgents,
                name: { client.displayName(for: $0) }, open: alphaOpenConversation,
                reply: { text, agent, key in
                    if case .accepted = await client.send(text, attachments: [], to: agent, idempotencyKey: key, alerts: false) { return true }
                    return false
                }), agentArtwork: { id in
                guard let agent = client.relayAgents.first(where: { $0.registrationID == id || $0.id == id }) else { return nil }
                let name = artworkName(for: client.displayCLI(for: agent))
                return name.isEmpty ? nil : name
            })
        case .sessions:
            AlphaSessionsView(model: client) { selection in
                if let agent = selection.agent { alphaOpenConversation(agent) }
            }
        case .settings:
            settingsContent
        }
    }
    private func alphaNewChat() {
        alphaChatID = UUID()
        orchestrator.reset()
        alphaNavigate(.orchestrator)
    }
    private func alphaNavigate(_ destination: AlphaPage) {
        alphaPage = destination
        switchPage(destination == .sessions ? .messages : .agents)
    }
    private func alphaOpenConversation(_ agent: RelayAgent) {
        alphaPage = .sessions
        page = agent.source == .conversation ? .messages : .agents
        selectAgent(agent)
        phonePath = [MobileConversationRoute(agent: agent)]
    }
    private func alphaAsk(_ text: String) {
        orchestrator.send(text) { turns in try await client.inferOrchestrator(turns) }
    }
    #endif

    private var alphaVoiceAgents: some View {
        NavigationStack {
            List(client.relayAgents.filter { !$0.isHuman && $0.isReachable() }) { agent in
                Button(client.displayName(for: agent)) {
                    alphaVoicePicker = false
                    voiceCalls.call(agent, client: client)
                }
            }
            .overlay {
                if !client.relayAgents.contains(where: { !$0.isHuman && $0.isReachable() }) {
                    ContentUnavailableView("No agents online", systemImage: "mic.slash",
                                           description: Text("Connect an agent on one of your machines to start a voice call."))
                }
            }
            .navigationTitle("Call an agent")
            .toolbar { Button("Cancel") { alphaVoicePicker = false } }
        }
    }

    private var workspace: some View {
        GeometryReader { geometry in
            let layout = WorkspaceSidebarLayout(width: geometry.size.width, collapsed: sidebarCollapsed)
            Group {
                if layout.isCompact {
                    phoneWorkspace
                } else {
                    HStack(spacing: 0) {
                        if layout.showsLeftSide {
                            HStack(spacing: 0) {
                                rail
                                Rectangle().fill(Color.primary.opacity(0.08)).frame(width: 1)
                                sidebar.frame(width: layout.sidebarWidth)
                                Rectangle().fill(Color.primary.opacity(0.08)).frame(width: 1)
                            }
                            .transition(.move(edge: .leading))
                        }
                        detail(layout).frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            }
            .background(RelaySurface.background)
        }
    }
    private func switchPage(_ item: WorkspacePage) {
        page = item
        selected = nil
        messageDraft = ""
        discardStagedAttachments()
        messageFocused = false
        client.selectConversation(nil)
        phonePath = []
        search = ""
        machineFilter = ""
        showHidden = false
        Task {
            await client.closeTerminal()
            await client.refresh()
        }
    }
    private var pinStorageKey: String {
        let workspace = client.cloudWorkspaceID ?? client.workspace
        let section = page.rawValue.lowercased().replacingOccurrences(of: " ", with: "-")
        return "relay.pinnedAgents.\(workspace).\(section)"
    }
    private func loadPinnedAgents() {
        pinnedAgentIDs = Set(UserDefaults.standard.stringArray(forKey: pinStorageKey) ?? [])
    }
    private func toggleSidebar() {
        withAnimation(.easeInOut(duration: 0.2)) {
            sidebarCollapsed = WorkspaceSidebarLayout.toggleStored()
        }
    }
    private func togglePinned(_ agent: RelayAgent) {
        if pinnedAgentIDs.contains(agent.id) { pinnedAgentIDs.remove(agent.id) }
        else { pinnedAgentIDs.insert(agent.id) }
        UserDefaults.standard.set(pinnedAgentIDs.sorted(), forKey: pinStorageKey)
    }
    private func selectAgent(_ agent: RelayAgent) {
        if selected?.id != agent.id {
            messageDraft = ""
            discardStagedAttachments()
        }
        selected = agent
        messageFocused = false
        client.selectConversation(agent)
        Task { await client.closeTerminal(); await client.loadHistory(for: agent) }
    }
    private func openSummarySearchResult(_ result: SummarySearchResult) {
        let agent = client.conversations.first { $0.sessionID == result.sessionID }
            ?? client.relayAgents.first { $0.sessionID == result.sessionID }
            ?? client.fleetAgents.first { $0.sessionID == result.sessionID }
        guard let agent else {
            showSummarySearch = false
            openURL(result.sessionURL)
            return
        }
        client.noteSummarySearchResult(result)
        page = agent.source == .conversation ? .messages : .agents
        search = ""
        showSummarySearch = false
        alphaPage = .sessions
        selectAgent(agent)
        phonePath = [MobileConversationRoute(agent: agent)]
    }
    private var rail: some View {
        VStack(spacing: 12) {
            Image("BrandMark").resizable().scaledToFit().frame(width: 35, height: 31)
                .padding(.top, 17).accessibilityLabel("Agent Relay")
            ForEach(WorkspacePage.allCases) { item in
                Button { switchPage(item) } label: {
                    Image(systemName: item.symbol).font(.system(size: 19, weight: .medium))
                        .foregroundStyle(page == item ? accent : .secondary)
                        .frame(width: 43, height: 43)
                        .background(page == item ? accent.opacity(0.11) : .clear, in: RoundedRectangle(cornerRadius: 9))
                }
                .buttonStyle(.plain).accessibilityLabel(item.rawValue)
            }
            Spacer()
            Button { showSettings = true } label: {
                Image(systemName: "gearshape").font(.system(size: 19)).foregroundStyle(.secondary)
                    .frame(width: 43, height: 43)
            }.buttonStyle(.plain).accessibilityLabel("Settings")
            Text(client.connected ? "●" : "○").font(.caption).foregroundStyle(client.connected ? .green : .orange)
                .padding(.bottom, 15).accessibilityLabel(client.connected ? "Connected" : "Disconnected")
        }
        .frame(width: 60).background(RelaySurface.secondary)
    }
    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                Text(client.workspace).font(.system(size: 14, weight: .semibold)).lineLimit(1)
                Text(client.account).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                if !client.messagingHandle.isEmpty {
                    Text(client.messagingHandle).font(.system(size: 11)).foregroundStyle(.tertiary).lineLimit(1)
                        .accessibilityLabel("Agents reach you as \(client.messagingHandle)")
                }
            }.padding(.horizontal, 18).padding(.top, 19).padding(.bottom, 18)
            Divider().padding(.bottom, 14)
            HStack {
                Text(listTitle)
                    .font(.system(size: 11, weight: .semibold)).tracking(0.7).foregroundStyle(.secondary)
                Spacer()
                Text(count(for: page).formatted()).font(.caption).foregroundStyle(.secondary)
                if page == .messages {
                    Button { showCompose = true } label: { Image(systemName: "square.and.pencil") }
                        .buttonStyle(.plain).foregroundStyle(accent).accessibilityLabel("New message")
                }
            }.padding(.horizontal, 19).padding(.bottom, 9)
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("Search", text: $search).textInputAutocapitalization(.never).autocorrectionDisabled()
                    .focused($sidebarSearchFocused)
                if sidebarSearchFocused {
                    Button { sidebarSearchFocused = false } label: {
                        Image(systemName: "keyboard.chevron.compact.down")
                    }.buttonStyle(.plain).accessibilityLabel("Hide keyboard").accessibilityIdentifier("Hide keyboard inline")
                }
            }.font(.system(size: 13)).padding(9)
                .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.08)))
                .padding(.horizontal, 12).padding(.bottom, 12)
            if page == .agents, SummarySearchFeature.isEnabled {
                Button { showSummarySearch = true } label: {
                    Label("Search all summaries", systemImage: "sparkles")
                        .font(.system(size: 13, weight: .medium))
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 5)
                }
                .buttonStyle(.plain).foregroundStyle(accent)
                .padding(.horizontal, 16).padding(.bottom, 10)
                .accessibilityIdentifier("Open summary search")
            }
            machinePicker.padding(.horizontal, 12).padding(.bottom, 10)
            if page == .agents {
                Button { openSpawn() } label: {
                    Label("Start an agent", systemImage: "plus.circle.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .frame(maxWidth: .infinity).padding(.vertical, 10)
                }
                .buttonStyle(.plain).foregroundStyle(accent)
                .background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: 9))
                .padding(.horizontal, 12).padding(.bottom, 10)
                Picker("Agents", selection: $showAll) {
                    Text("Active").tag(false)
                    Text("All").tag(true)
                }.pickerStyle(.segmented).padding(.horizontal, 12).padding(.bottom, 10)
            }
            List {
                ForEach(filtered) { agent in
                    agentRow(agent)
                        .listRowInsets(EdgeInsets(top: 0.5, leading: 8, bottom: 0.5, trailing: 8))
                        .listRowSeparator(.hidden).listRowBackground(Color.clear)
                        .swipeActions(edge: .trailing, allowsFullSwipe: true) { hideAction(agent) }
                        .swipeActions(edge: .leading) { forkSwipeAction(agent) }
                        .contextMenu { forkContextMenu(agent) }
                }
                if filtered.isEmpty {
                    Text(emptyListText).font(.caption).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity).padding(.top, 20)
                        .listRowSeparator(.hidden).listRowBackground(Color.clear)
                }
                if showsHiddenToggle {
                    hiddenToggle(font: .system(size: 12))
                        .listRowInsets(EdgeInsets(top: 6, leading: 17, bottom: 6, trailing: 8))
                        .listRowSeparator(.hidden).listRowBackground(Color.clear)
                }
            }
            .listStyle(.plain).scrollContentBackground(.hidden)
            .scrollDismissesKeyboard(.interactively)
            Divider()
            Button { Task { await client.refresh() } } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
                    .font(.system(size: 12)).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(15)
            }.buttonStyle(.plain)
        }
        .background(RelaySurface.grouped)
    }
    private func count(for page: WorkspacePage) -> Int {
        switch page {
        case .agents: client.relayAgents.filter { showAll || $0.isReachable() }.count
        case .messages: client.conversations.filter { client.hiddenConversationIDs.contains($0.id) == showHidden }.count
        }
    }
    private var listTitle: String {
        switch page {
        case .agents: "RELAY AGENTS"
        case .messages: showHidden ? "HIDDEN CONVERSATIONS" : "CONVERSATIONS"
        }
    }
    private var emptyListText: String {
        WorkspaceListPlaceholder.text(rosterLoaded: client.rosterLoaded)
    }
    /// Swipe left on a conversation to hide it on this device; nothing is deleted.
    @ViewBuilder private func hideAction(_ agent: RelayAgent) -> some View {
        if agent.source == .conversation {
            if client.hiddenConversationIDs.contains(agent.id) {
                Button { client.unhideConversation(agent) } label: { Label("Unhide", systemImage: "eye") }
                    .tint(accent)
            } else {
                Button { client.hideConversation(agent) } label: { Label("Hide", systemImage: "eye.slash") }
                    .tint(.gray)
            }
        }
    }
    private var showsHiddenToggle: Bool {
        page == .messages && (showHidden || !client.hiddenConversationIDs.isEmpty)
    }
    private func hiddenToggle(font: Font) -> some View {
        Button { showHidden.toggle() } label: {
            Label(showHidden ? "Show conversations" : "Show hidden (\(client.hiddenConversationIDs.count.formatted()))",
                  systemImage: showHidden ? "bubble.left.and.bubble.right" : "eye.slash")
                .font(font).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }.buttonStyle(.plain)
    }
    private var filtered: [RelayAgent] {
        let now = Date()
        let agents: [RelayAgent]
        switch page {
        case .agents: agents = client.relayAgents.filter { showAll || $0.isReachable() }
        case .messages: agents = client.conversations.filter { client.hiddenConversationIDs.contains($0.id) == showHidden }
        }
        let matching = agents.filter { agent in
            (agent.source == .channel || MobileMachineFilter.matches(agent.machine, selected: machineFilter)) &&
            // Search matches what the row shows (`AgentRowModel.searchText`).
            (search.isEmpty || client.rowModel(for: agent, now: now).matches(search))
        }
        return page == .agents ? client.listOrdered(matching, pinned: pinnedAgentIDs, now: now) : client.messagesOrdered(matching, pinned: pinnedAgentIDs)
    }
    private var machines: [String] {
        let agents = page == .agents ? client.relayAgents.filter { showAll || $0.isReachable() } : client.conversations
        return MobileMachineFilter.options(agents.map(\.machine))
    }
    private var machinePicker: some View {
        Menu {
            Button("All machines") { machineFilter = "" }
            ForEach(machines, id: \.self) { machine in
                Button(machine) { machineFilter = machine }
            }
        } label: {
            HStack {
                Image(systemName: "desktopcomputer")
                Text(machineFilter.isEmpty ? "All machines" : machineFilter).lineLimit(1)
                Spacer()
                Image(systemName: "chevron.down").font(.caption)
            }
            .font(.system(size: 12)).foregroundStyle(.secondary)
            .padding(.horizontal, 10).frame(height: 34)
            .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 8))
        }
    }
    private func agentName(_ agent: RelayAgent, font: Font, machineFont: Font) -> some View {
        HStack(spacing: 5) {
            Text(client.displayName(for: agent))
                .font(font).lineLimit(1).minimumScaleFactor(0.8)
            if agent.isHuman {
                // A person's handle is what agents address them by.
                Text(agent.name).font(machineFont).foregroundStyle(.secondary)
                    .lineLimit(1).minimumScaleFactor(0.75)
            } else if !agent.machine.isEmpty {
                Text("@\(agent.machine)").font(machineFont).foregroundStyle(.secondary)
                    .lineLimit(1).minimumScaleFactor(0.75)
            }
        }
    }
    private func pinButton(_ agent: RelayAgent) -> some View {
        let isPinned = pinnedAgentIDs.contains(agent.id)
        return Button { togglePinned(agent) } label: {
            Image(systemName: isPinned ? "pin.fill" : "pin")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(isPinned ? accent : Color.secondary)
                .frame(width: 34, height: 38)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(isPinned ? "Unpin \(agent.name)" : "Pin \(agent.name)")
    }
    private func detailSubtitle(_ agent: RelayAgent) -> String {
        let source = agent.subtitle.isEmpty ? agent.address : agent.subtitle
        guard !agent.machine.isEmpty else { return source }
        return source.split(separator: "·").map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { $0 != agent.machine }.joined(separator: " · ")
    }
    private var phoneWorkspace: some View {
        NavigationStack(path: $phonePath) {
            VStack(spacing: 0) {
                Picker("Section", selection: Binding(get: { page }, set: { switchPage($0) })) {
                    ForEach(WorkspacePage.allCases) { item in Text(item.rawValue).tag(item) }
                }
                .pickerStyle(.segmented).padding(.horizontal, 16).padding(.top, 12)
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Search \(page.rawValue.lowercased())", text: $search)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .focused($phoneSearchFocused)
                    // Inline, not a keyboard toolbar: a `.keyboard` toolbar
                    // declared at this stack's root also applied to the
                    // conversation pushed on top of it, and the keyboard bar it
                    // added sat over the bottom message composer.
                    if phoneSearchFocused {
                        Button { phoneSearchFocused = false } label: {
                            Image(systemName: "keyboard.chevron.compact.down")
                        }.buttonStyle(.plain).accessibilityLabel("Hide keyboard").accessibilityIdentifier("Hide keyboard inline")
                    }
                }
                .padding(11).background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 10))
                .padding(.horizontal, 16).padding(.top, 12)
                if page == .agents, SummarySearchFeature.isEnabled {
                    Button { showSummarySearch = true } label: {
                        Label("Search all summaries", systemImage: "sparkles")
                            .font(.subheadline.weight(.medium))
                            .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4)
                    }
                    .buttonStyle(.plain).foregroundStyle(accent)
                    .padding(.horizontal, 20).padding(.top, 8)
                    .accessibilityIdentifier("Open summary search")
                }
                machinePicker.padding(.horizontal, 16).padding(.top, 9)
                if page == .agents {
                    Button { openSpawn() } label: {
                        Label("Start an agent", systemImage: "plus.circle.fill")
                            .font(.subheadline.weight(.semibold))
                            .frame(maxWidth: .infinity).padding(.vertical, 11)
                    }
                    .buttonStyle(.plain).foregroundStyle(accent)
                    .background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: 10))
                    .padding(.horizontal, 16).padding(.top, 9)
                    Picker("Agents", selection: $showAll) {
                        Text("Active").tag(false)
                        Text("All").tag(true)
                    }.pickerStyle(.segmented).padding(.horizontal, 16).padding(.top, 9)
                }
                HStack {
                    Text(listTitle)
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Spacer()
                    Text(count(for: page).formatted()).font(.caption).foregroundStyle(.secondary)
                }.padding(.horizontal, 19).padding(.top, 16).padding(.bottom, 7)
                List {
                        ForEach(filtered) { agent in
                            agentRow(agent, phone: true)
                            .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 10))
                            .listRowInsets(EdgeInsets(top: 1.5, leading: 12, bottom: 1.5, trailing: 12))
                            .listRowSeparator(.hidden).listRowBackground(Color.clear)
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) { hideAction(agent) }
                            .swipeActions(edge: .leading) { forkSwipeAction(agent) }
                            .contextMenu { forkContextMenu(agent) }
                        }
                        if filtered.isEmpty {
                            Text(emptyListText).foregroundStyle(.secondary).padding(.top, 28)
                                .frame(maxWidth: .infinity)
                                .listRowSeparator(.hidden).listRowBackground(Color.clear)
                        }
                        if showsHiddenToggle {
                            hiddenToggle(font: .subheadline)
                                .listRowInsets(EdgeInsets(top: 10, leading: 19, bottom: 10, trailing: 12))
                                .listRowSeparator(.hidden).listRowBackground(Color.clear)
                        }
                }
                .listStyle(.plain).scrollContentBackground(.hidden)
                .contentMargins(.bottom, 20, for: .scrollContent)
                .scrollDismissesKeyboard(.interactively)
            }
            .background(RelaySurface.grouped)
            .navigationBarTitleDisplayMode(.inline)
            .modifier(WorkspaceLogoToolbar())
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { Task { await client.refresh() } } label: { Image(systemName: "arrow.clockwise") }
                        .accessibilityLabel("Refresh")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showSettings = true } label: { Image(systemName: "gearshape") }
                }
                if page == .messages {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { showCompose = true } label: { Image(systemName: "square.and.pencil") }
                            .accessibilityLabel("New message")
                    }
                }
            }
            .navigationDestination(for: MobileConversationRoute.self) { route in
                // The pushed chat observes the client itself: a send's history
                // must show without waiting for an unrelated change.
                ObservingContent(object: client) { phoneConversation(route) }
            }
        }
        .onChange(of: phonePath) { _, path in
            if path.isEmpty {
                selected = nil
                discardStagedAttachments()
                client.selectConversation(nil)
            }
        }
    }
    /// The chat pushed for `route` on a phone.
    private func phoneConversation(_ route: MobileConversationRoute) -> some View {
        let destination = route.agent
        let agent = selected?.id == route.id ? selected ?? destination : destination
        return agentDetail(agent, phone: true)
            .navigationTitle(client.displayName(for: agent))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if !client.usesAgentSessionLog(for: agent) && SessionFork.Placement.current == .menu {
                    ToolbarItem(placement: .topBarTrailing) { forkMenu(agent) }
                }
                // The navigation bar is never under the keyboard, so
                // this stays reachable however the thread lays out.
                if messageFocused {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button { messageFocused = false } label: {
                            Image(systemName: "keyboard.chevron.compact.down")
                        }
                        .accessibilityLabel("Hide keyboard")
                        .accessibilityIdentifier("Hide keyboard navigation")
                    }
                }
            }
            .onAppear {
                // Metadata changes may re-evaluate the destination;
                // only entering a different chat resets focus/history.
                if selected?.id != agent.id { selectAgent(agent) }
            }
            .onDisappear {
                // Popping back to the list is handled by the phonePath
                // change; this also runs when an iPad crosses the compact
                // width breakpoint with the same conversation still open,
                // so it must not drop staged files or a running upload.
                messageDraft = ""
                messageFocused = false
                Task { await client.closeTerminal() }
            }
    }
    /// A row of the agent or conversation list, in the sidebar and on iPhone.
    private func agentRow(_ agent: RelayAgent, phone: Bool = false) -> some View {
        let model = client.rowModel(for: agent)
        return HStack(spacing: 2) {
            Button {
                if phone { phonePath.append(MobileConversationRoute(agent: agent)) } else { selectAgent(agent) }
            } label: {
                AgentRowLabel(model: model, accent: accent, showsChevron: phone) {
                    avatar(agent, size: phone ? 40 : 36)
                }
                .padding(.leading, phone ? 12 : 9)
                .background(!phone && selected?.id == agent.id ? accent.opacity(0.10) : .clear,
                            in: RoundedRectangle(cornerRadius: 7))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(model.accessibilityLabel)
            .accessibilityAddTraits(!phone && selected?.id == agent.id ? .isSelected : [])
            pinButton(agent).padding(.trailing, phone ? 4 : 0)
        }
        // Only rows on screen ask for their session's brief.
        .onAppear { client.rowAppeared(agent) }
        .onChange(of: agent.sessionID) { _, _ in client.rowAppeared(agent) }
        .onDisappear { client.rowDisappeared(agent) }
    }
    @ViewBuilder
    private func avatar(_ agent: RelayAgent, size: CGFloat, identifier: String = "Person avatar") -> some View {
        if agent.source == .channel {
            Image(systemName: "number")
                .font(.system(size: size * 0.42, weight: .semibold)).foregroundStyle(accent)
                .frame(width: size, height: size)
                .background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: size * 0.26))
                .accessibilityLabel("Channel")
        } else if agent.isHuman {
            let url = client.personProfile(for: agent)?.avatarURL
            PersonAvatar(displayName: client.displayName(for: agent), handle: agent.name,
                         url: url, size: size, accent: accent, accessibilityID: identifier)
                // Reset image state synchronously when the person, URL or
                // signed-in workspace changes, including an open chat header.
                .id([client.cloudWorkspaceID ?? "", String(client.sessionGeneration),
                     agent.name, url?.absoluteString ?? ""])
        } else {
            agentAvatar(agent, size: size)
        }
    }
    private func agentAvatar(_ agent: RelayAgent, size: CGFloat) -> some View {
        let cli = client.displayCLI(for: agent)
        let artwork = artworkName(for: cli)
        return Group {
            if artwork.isEmpty {
                Image(systemName: "terminal")
                    .resizable().scaledToFit().foregroundStyle(.primary)
            } else if ["grok", "cursor", "opencode", "openai", "muse"].contains(cli) {
                Image(artwork).resizable().renderingMode(.template).scaledToFit().foregroundStyle(.primary)
            } else {
                Image(artwork).resizable().scaledToFit()
            }
        }
        .frame(width: size * 0.68, height: size * 0.68)
        .frame(width: size, height: size)
        .background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: size * 0.26))
        .accessibilityLabel(cli.isEmpty ? "Agent" : "\(cli) agent")
    }
    private func artworkName(for cli: String) -> String {
        switch cli {
        case "codex": "AgentCodex"
        case "claude": "AgentClaude"
        case "claudecode": "AgentClaudecode"
        case "grok": "AgentGrok"
        case "cursor": "AgentCursor"
        case "opencode": "AgentOpencode"
        case "openai": "AgentOpenai"
        case "muse": "AgentMuse"
        default: ""
        }
    }
    private func detail(_ layout: WorkspaceSidebarLayout) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                if layout.showsToggle {
                    Button { toggleSidebar() } label: {
                        Image(systemName: "sidebar.left").font(.system(size: 13))
                            .frame(width: 38, height: 38)
                    }
                    .buttonStyle(.plain).foregroundStyle(.secondary).padding(.leading, 8)
                    .accessibilityLabel("Toggle sidebar")
                    .accessibilityIdentifier("Toggle sidebar")
                }
                Text(page.rawValue).font(.system(size: 14, weight: .semibold))
                    .padding(.leading, layout.showsToggle ? 4 : 20)
                Spacer(minLength: 0)
                Button { Task { await client.refresh() } } label: {
                    Image(systemName: "arrow.clockwise").font(.system(size: 13))
                        .frame(width: 38, height: 38)
                }.buttonStyle(.plain).foregroundStyle(.secondary).accessibilityLabel("Refresh")
            }
            .background(RelaySurface.grouped)
            Divider()
            if let selected {
                agentDetail(selected)
            } else {
                VStack(spacing: 14) {
                    Image(systemName: page.symbol).font(.system(size: 45)).foregroundStyle(accent.opacity(0.6))
                    Text(page == .messages ? "Choose a conversation" : "Choose an agent")
                        .font(.title3.weight(.semibold))
                    Text("Send a message and see the response here.")
                        .font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    if page == .messages {
                        Button("New message") { showCompose = true }.buttonStyle(.borderedProminent)
                    } else if page == .agents {
                        Button { openSpawn() } label: { Label("New agent", systemImage: "plus") }
                            .buttonStyle(.borderedProminent)
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
    @ViewBuilder
    private func callButton(_ agent: RelayAgent) -> some View {
        if VoiceCallFeature.isEnabled, !agent.isHuman {
            Button { voiceCalls.call(agent, client: client) } label: {
                Label("Call", systemImage: "phone.fill").font(.caption.weight(.medium))
            }
            .buttonStyle(.bordered)
            .fixedSize()
            // A stood-down agent would never answer.
            .disabled(!client.isLive(agent))
            .accessibilityIdentifier("Voice call")
        }
    }
    @ViewBuilder
    private func forkButton(_ agent: RelayAgent, phone: Bool) -> some View {
        if SessionFork.offered(for: agent) {
            Button { openFork(agent) } label: {
                if phone {
                    Image(systemName: "arrow.triangle.branch").font(.caption.weight(.medium))
                } else {
                    Label("Fork", systemImage: "arrow.triangle.branch").font(.caption.weight(.medium))
                }
            }
            .buttonStyle(.bordered)
            .fixedSize()
            .disabled(!client.isLive(agent))
            .accessibilityLabel("Fork session")
            .accessibilityIdentifier("Fork session")
        }
    }
    @ViewBuilder
    private func forkMenu(_ agent: RelayAgent) -> some View {
        if SessionFork.offered(for: agent) {
            Menu {
                Button { openFork(agent) } label: { Label("Fork session", systemImage: "arrow.triangle.branch") }
                    .disabled(!client.isLive(agent))
            } label: {
                Image(systemName: "ellipsis.circle").font(.system(size: 17))
            }
            .accessibilityLabel("More")
            .accessibilityIdentifier("Agent actions")
        }
    }
    @ViewBuilder
    private func forkSwipeAction(_ agent: RelayAgent) -> some View {
        if SessionFork.Placement.current == .row, page == .agents, SessionFork.offered(for: agent), client.isLive(agent) {
            Button { openFork(agent) } label: { Label("Fork", systemImage: "arrow.triangle.branch") }
                .tint(accent)
        }
    }
    @ViewBuilder
    private func forkContextMenu(_ agent: RelayAgent) -> some View {
        if SessionFork.Placement.current == .row, page == .agents, SessionFork.offered(for: agent), client.isLive(agent) {
            Button { openFork(agent) } label: { Label("Fork session", systemImage: "arrow.triangle.branch") }
        }
    }
    private func openFork(_ agent: RelayAgent) {
        forkName = SessionFork.suggestedName(for: agent.name, taken: Set(client.relayAgents.map(\.name)))
        forkTask = ""
        forkNotice = nil
        forkAccepted = false
        forkSource = agent
    }

    /// `phone`: in the iPhone's navigation stack, whose bar holds the actions menu.
    private func agentDetail(_ agent: RelayAgent, phone: Bool = false) -> some View {
        VStack(spacing: 0) {
            if !client.usesAgentSessionLog(for: agent) {
            HStack(spacing: 12) {
                avatar(agent, size: 38, identifier: "Person header avatar")
                VStack(alignment: .leading, spacing: 3) {
                    agentName(agent, font: .system(size: 16, weight: .semibold), machineFont: .system(size: 11, weight: .medium, design: .monospaced))
                    if !detailSubtitle(agent).isEmpty {
                        Text(detailSubtitle(agent)).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer()
                if client.attachedID != nil {
                    Text(client.terminalEnded ? "Ended" : client.attachedMode == "drive" ? "Driving" : "Viewing")
                        .font(.caption).foregroundStyle(client.terminalEnded ? .secondary : accent)
                    Button("Detach") { Task { await client.closeTerminal() } }.buttonStyle(.bordered)
                    // Calling doesn't need the terminal closed: a call only messages the agent.
                    if agent.source != .channel { callButton(agent) }
                } else if agent.source == .channel {
                    if agent.isJoined {
                        Text("Joined").font(.caption).foregroundStyle(.secondary)
                    } else {
                        Button("Join") { Task { await client.joinChannel(agent) } }
                            .buttonStyle(.bordered).accessibilityIdentifier("Join channel")
                    }
                } else {
                    // An open conversation keeps a stood-down agent's history; say it is offline.
                    Text(!agent.isHuman && !client.isLive(agent) ? "Offline"
                         : agent.status.isEmpty ? "Agent" : agent.status.capitalized)
                        .font(.caption).foregroundStyle(.secondary)
                    callButton(agent)
                }
                if let target = releasableFleetAgent(for: agent) {
                    Button { releaseCandidate = target } label: {
                        if phone {
                            Image(systemName: "stop.circle").font(.caption.weight(.medium))
                        } else {
                            Label("Release", systemImage: "stop.circle")
                                .font(.caption.weight(.medium))
                        }
                    }
                    .buttonStyle(.bordered).tint(.red)
                    .fixedSize()
                    .accessibilityLabel("Release")
                    .disabled(releasingAgent)
                }
                switch SessionFork.Placement.current {
                case .header: forkButton(agent, phone: phone)
                case .menu: if !phone { forkMenu(agent) }
                case .row: EmptyView()
                }
            }.padding(.horizontal, 16).frame(height: 70)
            }
            if let notice = client.visibleHandoffNotice(for: agent) {
                HStack(alignment: .top, spacing: 8) {
                    VStack(alignment: .leading, spacing: 4) {
                        Label(notice.title, systemImage: notice.state == .failed ? "exclamationmark.circle" : "arrow.triangle.2.circlepath")
                            .font(.caption.weight(.medium))
                            .accessibilityIdentifier("Mobile handoff status")
                        if !notice.displayDetail.isEmpty { Text(notice.displayDetail).font(.caption) }
                        if let hint = notice.displayHint { Text(hint).font(.caption).foregroundStyle(.secondary) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if notice.state == .failed {
                        Button { client.dismissHandoffNotice(for: agent) } label: {
                            Image(systemName: "xmark").font(.caption.weight(.semibold))
                                .frame(width: 28, height: 28)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Dismiss mobile handoff notice")
                        .accessibilityIdentifier("Dismiss mobile handoff notice")
                    }
                }
                .foregroundStyle(notice.state == .failed ? Color.orange : Color.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16).padding(.vertical, 8)
            }
            if let notice = client.nativeContinuationNotice(for: agent) {
                Label(notice, systemImage: "desktopcomputer")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16).padding(.vertical, 8)
                    .accessibilityIdentifier("Mobile native continuation status")
            }
            if let notice = client.refreshNotice {
                // Messages may be out of date; a DM's next read retries on its own.
                Label(notice, systemImage: "arrow.clockwise")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 16).padding(.vertical, 8)
                    .accessibilityIdentifier("Conversation refresh status")
            }
            if !client.usesAgentSessionLog(for: agent) { Divider() }
            if client.attachedID != nil {
                summaryCard(for: agent)
                HStack(spacing: 12) {
                    Button("History") { showScreenHistory = true }
                    if client.attachedMode == "drive" {
                        Spacer()
                        Button("Older") { client.onTerminalScroll?(1) }
                        Button("Newer") { client.onTerminalScroll?(-1) }
                    } else {
                        Spacer()
                        Button("Browse in Drive") { Task { await client.attach(agent, mode: "drive") } }
                    }
                }
                .font(.caption).buttonStyle(.borderless).padding(.horizontal, 15).frame(height: 36)
                .background(Color(.tertiarySystemGroupedBackground))
                RelayTerminal(client: client).background(Color(red: 0.075, green: 0.12, blue: 0.17))
                if client.attachedMode == "drive" && !client.terminalEnded { terminalComposer }
            } else {
                conversation(for: agent)
            }
        }
    }

    private func alphaSessionTitle(_ agent: RelayAgent) -> some View {
        let current = client.relayAgents.first { $0.id == agent.id } ?? agent
        let row = client.rowModel(for: current)
        return VStack(spacing: 3) {
            Text(row.title ?? agent.name).font(.system(size: 17, weight: .semibold)).lineLimit(1)
            HStack(spacing: 5) {
                agentAvatar(current, size: 14)
                if row.title != nil { Text(agent.name).lineLimit(1) }
                if row.status == .waiting {
                    Text("Needs you").foregroundStyle(AlphaTheme.orange)
                } else if let activity = row.activity, activity != .idle {
                    Text(activity.label)
                        .foregroundStyle(activity == .working ? Color.green : Color.secondary)
                }
            }.font(.system(size: 13)).foregroundStyle(.secondary)
        }
        .frame(maxWidth: 240)
        .accessibilityIdentifier("Session log title")
    }

    private func alphaSessionActions(_ agent: RelayAgent) -> some View {
        Menu {
            Button("Summary", systemImage: "text.alignleft") { alphaSummaryAgent = agent }
            Button("Session diagnostics", systemImage: "info.circle") { diagnosticAgent = agent }
            #if DEBUG
            if SessionLogFixture.enabled {
                Button("Append test entry") {
                    SessionLogFixture.append()
                    Task {
                        if SessionLogFixture.unshared { await client.refreshAgentRelayLog(for: agent) }
                        else { await client.refreshSessionEvents(for: agent) }
                    }
                }
                Button("Load test earlier") {
                    Task {
                        sessionLogScroll.beginPrepending()
                        if SessionLogFixture.unshared { await client.refreshAgentRelayLog(for: agent, older: true) }
                        else { await client.loadOlderSessionEvents(for: agent) }
                        sessionLogScroll.finishPrepending()
                    }
                }
            }
            #endif
            if VoiceCallFeature.isEnabled, !agent.isHuman {
                Button("Call agent", systemImage: "phone") { voiceCalls.call(agent, client: client) }
                    .disabled(!client.isLive(agent))
            }
            if SessionFork.offered(for: agent) {
                Button("Fork session", systemImage: "arrow.triangle.branch") { openFork(agent) }
            }
            if let target = releasableFleetAgent(for: agent) {
                Button("Release", systemImage: "stop.circle", role: .destructive) { releaseCandidate = target }
                    .disabled(releasingAgent)
            }
        } label: {
            Image(systemName: "ellipsis").font(.system(size: 19, weight: .semibold))
        }.accessibilityLabel("Session actions")
    }
    private func releasableFleetAgent(for agent: RelayAgent) -> RelayAgent? {
        if agent.source == .channel { return nil }
        if agent.source == .drive { return agent.attachable ? agent : nil }
        let matches = client.fleetAgents.filter { $0.name == agent.name && $0.attachable }
        return matches.count == 1 ? matches.first : nil
    }
    private func summaryCard(for agent: RelayAgent) -> some View {
        let overview = client.summaries[agent.sessionID]
        let collapsed = collapsedOverviewIDs.contains(agent.id)
        let missingFromHistory = client.sessionsMissingFromHistory.contains(agent.sessionID)
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button {
                    if collapsed { collapsedOverviewIDs.remove(agent.id) }
                    else { collapsedOverviewIDs.insert(agent.id) }
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: collapsed ? "chevron.right" : "chevron.down")
                        Label("Agent overview", systemImage: "sparkles")
                    }.font(.system(size: 12, weight: .semibold))
                }.buttonStyle(.plain).accessibilityLabel(collapsed ? "Expand agent overview" : "Collapse agent overview")
                Spacer()
                if !collapsed && AgentOverviewState.offersGenerate(hasSessionID: !agent.sessionID.isEmpty,
                                                                    canLoadSummaries: client.canLoadSummaries,
                                                                    missingFromHistory: missingFromHistory) {
                    Button(RelaySite.current == .staging ? "Refresh" : (overview?.hasSummary == true ? "Regenerate" : "Generate")) {
                        Task { await client.requestSummary(for: agent) }
                    }
                    .font(.caption).buttonStyle(.borderless)
                    .disabled(overview?.pending == true || overview?.status == .loading)
                }
            }
            if collapsed {
                if let overview, overview.hasSummary {
                    Text(overview.title.isEmpty ? overview.description : overview.title).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                } else if !agent.objective.isEmpty {
                    Text(agent.objective).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                } else if !agent.sessionTitle.isEmpty {
                    Text(agent.sessionTitle).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                }
            } else if let overview, overview.hasSummary {
                if !overview.title.isEmpty {
                    Text(overview.title).font(.system(size: 13, weight: .medium))
                }
                Text(overview.description).font(.system(size: 12)).foregroundStyle(.secondary)
                    .lineLimit(3)
            } else {
                if !agent.sessionTitle.isEmpty {
                    Text(agent.sessionTitle).font(.system(size: 13, weight: .medium))
                }
                if !agent.objective.isEmpty {
                    Text("Published objective").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(agent.objective).font(.system(size: 12)).foregroundStyle(.secondary)
                        .lineLimit(4)
                }
                if let goal = client.goals[agent.sessionID], !goal.isEmpty {
                    Text("Original request").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(goal).font(.system(size: 12)).foregroundStyle(.secondary)
                        .lineLimit(4)
                }
                Text(AgentOverviewState.hint(hasSessionID: !agent.sessionID.isEmpty,
                                             hasObjective: !agent.objective.isEmpty,
                                             canLoadSummaries: client.canLoadSummaries,
                                             loading: overview?.status == .loading,
                                             missingFromHistory: missingFromHistory))
                    .font(.system(size: 12)).foregroundStyle(.secondary)
                    .accessibilityIdentifier("Agent overview hint")
            }
            if !collapsed && overview?.pending == true {
                Text(overview?.status == .queued ? "Summary queued. This may take a few minutes." : "Generating summary…")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if !collapsed, let problem = overview?.error {
                Text(problem).font(.caption).foregroundStyle(.red)
            }
            if !collapsed {
                sessionSummarySection(for: agent)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RelaySurface.secondary)
        .task(id: "\(agent.id):\(agent.sessionID):\(client.canLoadSummaries)") {
            await client.loadSummary(for: agent)
        }
        .task(id: "\(agent.id):\(agent.sessionID):\(client.canLoadSummaries):goal") {
            await client.loadGoal(for: agent)
        }
        .task(id: "\(agent.id):\(agent.sessionID):\(client.canLoadSummaries):\(client.sessionSources[agent.sessionID] ?? ""):\(client.sessionRevisions[agent.sessionID] ?? ""):session-summary") {
            await client.loadSessionSummary(for: agent)
        }
    }
    /// The hosted session summary. Nothing shows while it loads: most
    /// sessions have none yet, and the card must never spin.
    @ViewBuilder private func sessionSummarySection(for agent: RelayAgent) -> some View {
        switch client.sessionSummaryState(for: agent.sessionID) {
        case .ready(let text, let isShort):
            Text("Session summary").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            Text(text).font(.system(size: 12)).foregroundStyle(.secondary)
                .lineLimit(isShort ? 4 : 12)
                .accessibilityIdentifier("Session summary")
            if isShort {
                Text("Short summary").font(.caption2).foregroundStyle(.tertiary)
            }
        case .empty:
            Text("No summary yet").font(.caption).foregroundStyle(.secondary)
        case .unavailable:
            HStack(spacing: 8) {
                Text("Summary unavailable").font(.caption).foregroundStyle(.secondary)
                Button("Retry") {
                    Task { await client.loadSessionSummary(for: agent, force: true) }
                }
                .font(.caption).buttonStyle(.borderless)
            }
        case .hidden, nil:
            EmptyView()
        }
    }
    private var screenHistoryView: some View {
        NavigationStack {
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        Text("Screens captured since this attach began. Earlier agent output may require Drive mode.")
                            .font(.caption).foregroundStyle(.secondary).padding(.horizontal)
                        ForEach(Array(client.screenHistory.enumerated()), id: \.offset) { index, screen in
                            Text(screen)
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(Color(red: 0.84, green: 0.90, blue: 0.96))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(12)
                                .background(Color(red: 0.075, green: 0.12, blue: 0.17), in: RoundedRectangle(cornerRadius: 8))
                                .padding(.horizontal)
                                .id(index)
                        }
                    }.padding(.vertical)
                }
                .onAppear { if let last = client.screenHistory.indices.last { reader.scrollTo(last, anchor: .bottom) } }
            }
            .navigationTitle("Screen history")
            .toolbar { Button("Done") { showScreenHistory = false } }
        }
    }
    private func conversation(for agent: RelayAgent) -> some View {
        let pending = shownPending(for: agent)
        let scrollRequest = MobileChatScrollRequest(
            pending: pending.map(\.id),
            messages: client.messages.map(\.id))
        let sessionApplies = client.sessionEventsAvailable(for: agent)
        let store = sessionApplies ? client.sessionEvents[agent.sessionID] : nil
        let isSessionLog = client.usesAgentSessionLog(for: agent)
        let relayLog = isSessionLog ? client.agentRelayLog(for: agent) : nil
        let events = ((store?.events ?? []) + (relayLog?.activity ?? [])).enumerated().sorted {
            let left = $0.element.ts ?? .distantPast, right = $1.element.ts ?? .distantPast
            return left == right ? $0.offset < $1.offset : left < right
        }.map(\.element)
        let rows = SessionTimeline.items(
            messages: client.messages, events: events,
            pending: pending.map { SessionTimeline.Pending(text: $0.text, createdAt: $0.createdAt) },
            me: client.messagingHandle, relayLog: relayLog.map { Array($0.messages.values) } ?? [])
        let timeline = SessionTimeline.grouped(rows)
        let turnOpen = SessionTurn.isOpen(rows, events: store?.events ?? [], me: client.messagingHandle)
        // The roster's record when it has one: the open chat's copy can be stale.
        let presence = client.relayAgents.first { $0.name == agent.name } ?? agent
        let offline = SessionTurn.isOffline(status: presence.status, lastSeen: presence.lastSeen, now: Date())
        let placeholder = SessionTimeline.placeholder(
            hasRows: !timeline.isEmpty || !pending.isEmpty,
            historyChecked: (client.historyCheckedConversation == agent.id || client.historyLoaded(for: agent)) &&
                (!isSessionLog || relayLog?.loaded == true || !timeline.isEmpty),
            sessionApplies: sessionApplies, sessionSettled: client.sessionEventsSettled(for: agent))
        let lastMineID = client.messages.last(where: \.mine)?.id
        // A question card reads the messages after its own, so it takes its
        // message's place among the messages, not among the timeline's rows.
        let messagePositions = Dictionary(client.messages.enumerated().map { ($0.element.id, $0.offset) },
                                          uniquingKeysWith: { first, _ in first })
        let lastEventID = store?.newest?.id
        let relayMarker = (relayLog?.rows.last?.id ?? "") + "|" + (relayLog?.activity.last?.id ?? "")
        // The chat's newest message, sent or received: it sets the poll's
        // pace with the newest event.
        let chatActivityAt = (client.messages.compactMap(\.createdAt) + pending.map(\.createdAt)).max()
        // Restarts on another chat, on a new message in this one (a read
        // follows, at most one per 5 s) and when the live stream connects or
        // drops, and stops in the background: no reads there.
        let sessionIsLive = client.sessionIsLive(for: agent)
        let pollID = "\(agent.id)|\(agent.sessionID)|\(sessionApplies)|\(scenePhase == .active)|"
            + "\(client.messages.last?.id ?? "")|\(pending.last?.id ?? "")|\(sessionIsLive)|\(store?.needsResync == true)"
        // Following the live stream does not restart on a message.
        let liveID = "live|\(agent.id)|\(agent.sessionID)|\(client.sessionLiveSource(for: agent) ?? "")|\(client.sessionLiveTaskRevision(for: agent))|"
            + "\(client.cloudWorkspaceID ?? "")|\(client.sessionGeneration)|\(scenePhase == .active)"
        return VStack(spacing: 0) {
            if agent.source == .drive {
                HStack(spacing: 10) {
                    Button { Task { await client.attach(agent, mode: "drive") } } label: {
                        Label("Drive session", systemImage: "keyboard")
                    }.buttonStyle(.borderedProminent).disabled(!agent.attachable)
                    Button { Task { await client.attach(agent, mode: "view") } } label: {
                        Label("View only", systemImage: "eye")
                    }.buttonStyle(.bordered).disabled(!agent.attachable)
                    Spacer()
                }.padding(18)
                Divider()
            }
            ScrollViewReader { proxy in
                GeometryReader { geometry in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: isSessionLog ? 16 : 12) {
                            if agent.source != .channel && !isSessionLog { summaryCard(for: agent) }
                            if isSessionLog {
                                alphaSessionCoverage(agent, relayLog: relayLog, store: store)
                                if relayLog?.hasOlder == true {
                                    Button("Load earlier Relay messages", systemImage: "arrow.up.circle") {
                                        Task {
                                            sessionLogScroll.beginPrepending()
                                            await client.refreshAgentRelayLog(for: agent, older: true)
                                            sessionLogScroll.finishPrepending()
                                        }
                                    }.font(.footnote).frame(maxWidth: .infinity)
                                }
                            }
                            if agent.source != .channel, !agent.isHuman, !sessionApplies, !isSessionLog {
                                Text("This agent's session is not available here.")
                                    .font(.caption).foregroundStyle(.secondary)
                                    .frame(maxWidth: .infinity)
                                    .accessibilityIdentifier("Session unavailable")
                            }
                            if let store, store.hasOlder {
                                OlderSessionRow(cursorKey: "\(agent.id)|\(store.olderCursor ?? "restart")",
                                                autoLoads: !isSessionLog && !store.olderAutoLoadStopped) {
                                    await loadOlder(for: agent)
                                }
                            }
                            if placeholder == .loading {
                                HStack(spacing: 8) {
                                    ProgressView()
                                    Text("Loading conversation…").font(.subheadline).foregroundStyle(.secondary)
                                }
                                .frame(maxWidth: .infinity).padding(.top, timeline.isEmpty ? 45 : 0)
                                .accessibilityElement(children: .combine)
                                .accessibilityIdentifier("Conversation loading")
                            } else if placeholder == .empty {
                                Text(isSessionLog ? "Waiting for shared session activity."
                                     : agent.source == .channel ? "No messages yet. Everyone in \(agent.address) will see what you send."
                                     : "No messages yet. Send one to keep this agent moving.")
                                    .font(.subheadline).foregroundStyle(.secondary)
                                    .frame(maxWidth: .infinity).padding(.top, 45)
                            }
                            if let store, store.unavailable && !isSessionLog {
                                Text(store.loaded ? "Newer session activity is not available for this session."
                                     : "Session activity is not available for this session.")
                                    .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                            } else if let store, store.failures > 0 && !isSessionLog {
                                Text(store.loaded ? "Session activity could not refresh. Retrying…"
                                     : "Session activity could not load. Retrying…")
                                    .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity)
                            }
                            ForEach(Array(timeline.enumerated()), id: \.element.id) { index, item in
                                if let date = item.date,
                                   ChatTimestamps.startsGroup(at: date, after: index == 0 ? nil : timeline[index - 1].date) {
                                    Text(ChatTimestamps.divider(date))
                                        .font(.system(size: 11, weight: .medium))
                                        .foregroundStyle(.secondary)
                                        .frame(maxWidth: .infinity)
                                        .padding(.top, 15).padding(.bottom, 4)
                                }
                                Group { switch item {
                                case .message(let message):
                                    if let position = messagePositions[message.id],
                                       let question = questionCard(message, at: position, in: agent) {
                                        VStack(alignment: .leading) {
                                            question
                                            threadButton(id: message.id, rootID: message.thread.rootID,
                                                         count: MessageThreads.replyCount(for: message, in: client.messages), in: agent)
                                        }
                                    } else {
                                        messageRow(message, in: agent, showsDelivery: message.mine && (agent.source != .channel || message.id == lastMineID))
                                    }
                                case .event(let row):
                                    messageTimeRow(at: row.event.ts) {
                                        VStack(alignment: row.mark?.isIncoming == true ? .trailing : .leading, spacing: 3) {
                                            SessionEventBubble(row: row, agentName: agent.name, accent: accent,
                                                               pictures: attachmentPictureContext)
                                            if row.event.key.source == "relaycast",
                                               let message = relayLog?.messages[row.event.key.eventID] {
                                                sessionLogDelivery(message, in: agent)
                                                threadButton(id: message.id, rootID: message.thread.rootID,
                                                             count: max(message.thread.replyCount, relayLog?.messages.values.filter { $0.thread.rootID == message.id }.count ?? 0), in: agent,
                                                             canReply: message.counterpart == client.messagingHandle, readContext: .sharedLog)
                                            }
                                        }
                                    }.id(MobileChatScrollTarget.message(row.id))
                                case .activity(let group):
                                    SessionActivityGroupView(group: group, agentName: agent.name, accent: accent)
                                        .id(MobileChatScrollTarget.message(group.id))
                                } }.background {
                                    if isSessionLog { SessionLogRowAnchor(position: sessionLogScroll, id: item.id) }
                                }
                            }
                            ForEach(pending) { pending in
                                messageTimeRow(at: pending.createdAt) {
                                    HStack {
                                        Spacer(minLength: 45)
                                        Button {
                                            guard pending.state == .failed else { return }
                                            retry(pending.id, to: agent)
                                        } label: {
                                            VStack(alignment: .trailing, spacing: 5) {
                                                Text(ChatLinks.render(pending.text)).font(.system(size: isSessionLog ? 17 : 14)).tint(accent)
                                                    .accessibilityValue("Sent \(ChatTimestamps.divider(pending.createdAt))")
                                                // The whole failed bubble is the tap-to-edit button, so its
                                                // attachments are labels, not nested download buttons.
                                                ForEach(pending.attachments) { attachment in
                                                    attachmentLabel(attachment, downloadable: false)
                                                }
                                                outgoingStatus(pending.state).font(.system(size: 10))
                                            }
                                            .padding(isSessionLog ? 14 : 12)
                                            .background(isSessionLog ? AlphaTheme.field : accent.opacity(0.12),
                                                        in: RoundedRectangle(cornerRadius: isSessionLog ? 20 : 12))
                                        }.buttonStyle(.plain)
                                        .contextMenu {
                                            if pending.state == .failed {
                                                Button("Edit message", systemImage: "pencil") {
                                                    messageDraft = pending.text
                                                    uploadedAttachments = pending.attachments
                                                    outgoing.discard(pending.id)
                                                    messageFocused = true
                                                }
                                            }
                                        }
                                    }
                                }.id(MobileChatScrollTarget.pending(pending.id))
                            }
                            #if DEBUG
                            if QuestionCardFixture.enabled {
                                // The composer's state for the UI test's kept tree; fixture launches only.
                                Text(QuestionCardFixture.report(outgoing: outgoing.all, historyIDs: historyRows.map(\.id),
                                                                selected: selected?.id))
                                    .font(.system(size: 6)).foregroundStyle(.secondary)
                                    .accessibilityIdentifier("Question fixture report")
                            }
                            #endif
                            if let store {
                                SessionWorkingRow(open: turnOpen, newestEventAt: store.newest?.ts, offline: offline)
                            }
                            Color.clear.frame(height: 1)
                                .id(MobileChatScrollTarget.end)
                                .onAppear { if !isSessionLog { chatPosition.atBottom = true } }
                                .onDisappear { if !isSessionLog { chatPosition.atBottom = false } }
                        }.padding(isSessionLog ? 16 : 20)
                        // Fill the visible message area so a tap below a short
                        // thread counts as empty space too; the reader's height
                        // already excludes the composer inset and the keyboard,
                        // and a minimum never shortens a longer thread. The hit
                        // target sits behind the messages: bubbles, links and
                        // buttons keep their taps, only empty space hides the keyboard.
                        .frame(maxWidth: .infinity, minHeight: geometry.size.height, alignment: .top)
                        .dismissesKeyboardOnBackgroundTap()
                        .background {
                            if isSessionLog {
                                SessionLogScrollProbe(position: sessionLogScroll, identity: agent.id + "|" + agent.sessionID,
                                    loadEarlier: store?.hasOlder == true && store?.olderAutoLoadStopped == false
                                        ? { Task { await loadOlder(for: agent) } } : nil)
                            }
                        }
                    }
                    .accessibilityIdentifier("Conversation thread")
                    .accessibilityValue(sessionLogTestValue(store: store, relayLog: relayLog))
                    .background(isSessionLog ? AlphaTheme.background : RelaySurface.background)
                    .scrollDismissesKeyboard(.interactively)
                    .simultaneousGesture(
                        DragGesture(minimumDistance: 15).updating($revealedTimeWidth) { drag, width, _ in
                            let horizontal = drag.translation.width
                            if horizontal < -10 && abs(horizontal) > abs(drag.translation.height) * 1.3 {
                                width = min(80, -horizontal)
                            }
                        }
                    )
                    .task(id: scrollRequest) {
                        guard !isSessionLog else { return }
                        // A send can insert history and remove its pending row in
                        // one update. Reconcile once, then scroll to the end:
                        // the new bubble or message is there, with any session
                        // rows and "Working…" after it, and the end row is never removed.
                        await Task.yield()
                        guard !Task.isCancelled, let destination = scrollRequest.destination else { return }
                        withAnimation { proxy.scrollTo(destination, anchor: .bottom) }
                    }
                    .onChange(of: lastEventID) { previous, _ in
                        guard !isSessionLog else { return }
                        // The first page lands at the end; later events only
                        // follow a reader who is already there.
                        guard previous == nil || chatPosition.atBottom else { return }
                        proxy.scrollTo(MobileChatScrollTarget.end, anchor: .bottom)
                    }
                    .onChange(of: relayMarker) { _, _ in
                        guard !isSessionLog else { return }
                        guard chatPosition.atBottom else { return }
                        proxy.scrollTo(MobileChatScrollTarget.end, anchor: .bottom)
                    }
                    .onChange(of: store?.events.first?.id) { _, oldest in
                        guard !isSessionLog else { return }
                        // An older page's rows are in the chat now: keep the
                        // row that was first before it at the top.
                        guard let anchor = olderPageAnchor else { return }
                        switch anchor.step(sessionID: agent.sessionID, oldestID: oldest, items: timeline) {
                        case .wait: break
                        case .drop: olderPageAnchor = nil
                        case .scroll(let id):
                            olderPageAnchor = nil
                            // Relay and event rows share the `.message` scroll namespace.
                            proxy.scrollTo(MobileChatScrollTarget.message(id), anchor: .top)
                        }
                    }
                    .task(id: pollID) {
                        // The live stream delivers events; polling is for when it can't.
                        guard sessionApplies, scenePhase == .active, !sessionIsLive else { return }
                        while !Task.isCancelled {
                            // A burst of messages restarts this task each time;
                            // reads of one session stay 5 s apart.
                            let wait = client.sessionEventReadWait(for: agent)
                            if wait > 0 {
                                try? await Task.sleep(for: .seconds(wait))
                                if Task.isCancelled { return }
                            }
                            await client.refreshSessionEvents(for: agent)
                            // Nil: no timer (activity a week old with no failed
                            // read, or the session is unavailable). Opening the
                            // chat, returning to the foreground or a new message
                            // reads again.
                            guard let delay = client.sessionEventPollDelay(for: agent, chatActivityAt: chatActivityAt) else { return }
                            try? await Task.sleep(for: .seconds(delay))
                        }
                    }
                    .task(id: liveID) {
                        guard sessionApplies, scenePhase == .active else { return }
                        await client.followSessionLive(for: agent)
                    }
                    .task(id: "relay-log|\(agent.id)|\(agent.sessionID)|\(client.cloudWorkspaceID ?? "")|\(client.sessionGeneration)|\(scenePhase == .active)") {
                        guard isSessionLog, scenePhase == .active else { return }
                        while !Task.isCancelled {
                            await client.refreshAgentRelayLog(for: agent)
                            let log = client.agentRelayLog(for: agent)
                            let failures = min(log?.failures ?? 0, 4)
                            let delay = log?.unavailable == true || log?.denied == true ? 60.0 : min(60, 5 * pow(2, Double(failures)))
                            do { try await Task.sleep(for: .seconds(delay)) } catch { return }
                        }
                    }
                }
            }
            // Inside the composer's inset, so it rises with a taller draft
            // and with the keyboard.
            .overlay(alignment: .bottomTrailing) {
                if isSessionLog { SessionLogJumpButton(position: sessionLogScroll) }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                messageComposer(for: agent)
                    .background(isSessionLog ? AlphaTheme.background : RelaySurface.background)
            }
        }
    }

    @ViewBuilder
    private func alphaSessionCoverage(_ agent: RelayAgent, relayLog: AgentRelayLog?, store: SessionEventStore?) -> some View {
        if relayLog?.denied == true {
            Text("Sign in again to sync this agent’s Relay messages.")
                .font(.footnote).foregroundStyle(.secondary).accessibilityIdentifier("Session log coverage")
        } else if store?.loaded != true || store?.unavailable == true || (store?.failures ?? 0) > 0 {
            VStack(alignment: .leading, spacing: 4) {
                Text("Relay messages and live activity")
                    .font(.footnote.weight(.medium))
                Text(store?.loaded == true ? "Showing saved session events while the transcript reconnects."
                     : "The full transcript and tool output aren’t available here yet.")
                    .font(.footnote).foregroundStyle(.secondary)
                if relayLog?.unavailable == true || (relayLog?.failures ?? 0) > 0 {
                    Text("Relay history couldn’t refresh. Showing available activity.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("Session log coverage")
        } else if relayLog?.channelsUnavailable == true {
            Text("Some Relay channel history is unavailable. Shared transcript and direct messages are shown.")
                .font(.footnote).foregroundStyle(.secondary).accessibilityIdentifier("Session log coverage")
        }
    }
    private func messageRow(_ message: RelayMessage, in agent: RelayAgent, showsDelivery: Bool) -> some View {
        let alpha = client.usesAgentSessionLog(for: agent)
        return messageTimeRow(at: message.createdAt) {
            VStack(alignment: .trailing, spacing: 3) {
            HStack(alignment: .bottom) {
                if message.mine {
                    Spacer(minLength: 45)
                } else if agent.source == .channel {
                    // Several people and agents share a channel,
                    // so each message shows who sent it.
                    avatar(client.sender(of: message), size: 28, identifier: "Message sender avatar")
                }
                VStack(alignment: .leading, spacing: 5) {
                    Text(ChatLinks.render(message.text)).font(.system(size: alpha ? 17 : 14))
                        .textSelection(.enabled).tint(accent)
                        .accessibilityValue(message.createdAt.map {
                            "\(message.mine ? "Sent" : "Received") \(ChatTimestamps.divider($0))"
                        } ?? "")
                    ForEach(message.attachments) { attachment in
                        attachmentView(attachment)
                    }
                    if !alpha { Text(senderLabel(message, in: agent))
                        .font(.system(size: 10)).foregroundStyle(.secondary)
                        .lineLimit(1)
                    }
                }
                .padding(.horizontal, alpha ? (message.mine ? 14 : 0) : 12)
                .padding(.vertical, alpha ? (message.mine ? 10 : 0) : 12)
                .background(alpha ? (message.mine ? AlphaTheme.field : Color.clear)
                            : (message.mine ? accent.opacity(0.12) : RelaySurface.secondary),
                            in: RoundedRectangle(cornerRadius: alpha ? 20 : 12))
                if !message.mine { Spacer(minLength: 45) }
            }
            if message.hasServerID {
                threadButton(id: message.id, rootID: message.thread.rootID,
                             count: MessageThreads.replyCount(for: message, in: client.messages), in: agent)
            }
            // Part of the row so it scrolls into view and
            // slides with the bubble when times are revealed.
            if showsDelivery {
                deliveryStatus(client.deliveryLabel(for: message, to: agent))
                    // Restarts when what a lookup would answer for changes,
                    // such as the recipient's record arriving.
                    .task(id: scenePhase == .active ? client.outgoingReceiptBinding(for: agent, message: message.id) : nil) {
                        guard scenePhase == .active else { return }
                        await client.followReceipt(for: agent, message: message)
                    }
            }
            }
        }.id(MobileChatScrollTarget.message(message.id))
    }
    private func threadButton(id: String, rootID: String?, count: Int, in agent: RelayAgent,
                              canReply: Bool = true, readContext: MessageThreadReadContext = .conversation) -> some View {
        Button {
            messageFocused = false
            messageThread = MessageThreadPresentation(messageID: rootID ?? id, agent: agent, canReply: canReply,
                                                      readContext: readContext)
        } label: {
            Label(rootID != nil ? "View thread" : count > 0 ? "\(count) \(count == 1 ? "reply" : "replies")" : "Reply in thread",
                  systemImage: "bubble.left.and.bubble.right")
                .font(.caption).frame(minHeight: 44)
        }
        .accessibilityIdentifier("Open thread \(id)")
    }
    @ViewBuilder
    private func sessionLogDelivery(_ message: AgentRelayLog.Message, in agent: RelayAgent) -> some View {
        if let receipt = client.sessionLogReceipt(for: message, in: agent) {
            deliveryStatus(receipt.label(sendState: "Sent", sentAt: message.date))
                .task(id: scenePhase == .active ? client.sessionLogRecipientIsAgent(message, in: agent) : nil) {
                    guard scenePhase == .active else { return }
                    await client.followSessionLogReceipt(for: message, in: agent)
                }
        }
    }
    private func deliveryStatus(_ label: String) -> some View {
        Text(label)
            .font(.system(size: 10, weight: .medium)).foregroundStyle(.secondary)
            .accessibilityIdentifier("Delivery status")
    }
    /// Reads the next older page. The scroll that keeps the reader's place
    /// is not made here but when the page's rows are in the chat (the
    /// conversation's change of oldest event), from the store as it is when
    /// the load starts, not a row id captured when the load was scheduled.
    private func loadOlder(for agent: RelayAgent) async {
        if client.usesAgentSessionLog(for: agent) {
            sessionLogScroll.beginPrepending()
            await client.loadOlderSessionEvents(for: agent)
            sessionLogScroll.finishPrepending()
            return
        }
        let anchor = OlderPageAnchor(sessionID: agent.sessionID, oldest: client.sessionEvents[agent.sessionID]?.events.first)
        olderPageAnchor = anchor
        await client.loadOlderSessionEvents(for: agent)
        // A load that moved nothing leaves no anchor for a later change.
        if let anchor, olderPageAnchor == anchor,
           client.sessionEvents[agent.sessionID]?.events.first?.id == anchor.oldestID {
            olderPageAnchor = nil
        }
    }
    private func sessionLogTestValue(store: SessionEventStore?, relayLog: AgentRelayLog?) -> String {
        #if DEBUG
        if SessionLogFixture.enabled { return "events=\(store?.events.count ?? 0) relay=\(relayLog?.messages.count ?? 0)" }
        #endif
        return ""
    }
    @ViewBuilder
    private func outgoingStatus(_ state: OutgoingMessage.State) -> some View {
        switch state {
        case .sending: Label("Sending…", systemImage: "clock")
        case .sent: Label("Sent", systemImage: "checkmark")
        case .failed: Label("Could not confirm send · tap to retry", systemImage: "exclamationmark.circle")
        }
    }
    /// The bubbles of `agent`'s conversation as shown: reconciled with its
    /// loaded history when drawn, so a bubble never shows beside its own row
    /// even if the reconcile of the stored state does not reach this view.
    private func shownPending(for agent: RelayAgent) -> [OutgoingMessage] {
        let shown = client.historyLoaded(for: agent) ? outgoing.reconciled(agentID: agent.id, with: historyRows) : outgoing
        return shown.messages(for: agent.id)
    }
    /// The open conversation's history rows that carry a server id, as the
    /// composer reconciles its outgoing messages with them.
    private var historyRows: [OutgoingHistoryRow] {
        client.messages.filter(\.hasServerID).map {
            OutgoingHistoryRow(id: $0.id, text: $0.text, attachmentIDs: $0.attachments.map(\.id),
                               mine: $0.mine, createdAt: $0.createdAt, threadID: $0.thread.rootID)
        }
    }
    private func senderLabel(_ message: RelayMessage, in agent: RelayAgent) -> String {
        if agent.source == .channel {
            return message.mine ? "You" : client.displayName(for: client.sender(of: message))
        }
        return message.sender.isEmpty ? (message.mine ? "You" : agent.name) : message.sender
    }
    private func messageTimeRow<Content: View>(at date: Date?,
                                                @ViewBuilder content: () -> Content) -> some View {
        ZStack(alignment: .trailing) {
            if let date {
                Text(ChatTimestamps.time(date))
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
                    .frame(width: 76, alignment: .trailing)
                    .opacity(min(1, revealedTimeWidth / 25))
                    .accessibilityHidden(revealedTimeWidth < 10)
            }
            content().offset(x: -revealedTimeWidth)
        }
    }
    private func messageComposer(for agent: RelayAgent) -> some View {
        let uploadingAttachments = attachmentUploadState.isUploading(for: agent.id)
        let alpha = client.usesAgentSessionLog(for: agent)
        let recipient = alpha && !agent.machine.isEmpty ? "\(agent.name) on \(agent.machine)"
            : agent.source == .channel ? agent.address : agent.name
        return VStack(spacing: 0) {
            if uploadingAttachments {
                HStack(spacing: 7) {
                    ProgressView().controlSize(.small)
                    Text("Uploading attachment…").font(.caption).foregroundStyle(.secondary)
                    Spacer()
                }.padding(.horizontal, 16).padding(.vertical, 7)
            }
            if !uploadedAttachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(uploadedAttachments) { attachment in
                            HStack(spacing: 6) {
                                Image(systemName: "paperclip")
                                Text(attachment.filename).lineLimit(1).frame(maxWidth: 150)
                                Button { uploadedAttachments.removeAll { $0.id == attachment.id } } label: {
                                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                                }.buttonStyle(.plain).accessibilityLabel("Remove \(attachment.filename)")
                            }
                            .font(.caption).padding(.horizontal, 9).padding(.vertical, 7)
                            .background(RelaySurface.secondary, in: Capsule())
                        }
                    }.padding(.horizontal, 14).padding(.vertical, 7)
                }
            }
            if !alpha { Divider() }
            HStack(alignment: .bottom, spacing: 10) {
                Button { showFileImporter = true } label: {
                    Image(systemName: alpha ? "plus" : "paperclip").font(.system(size: 17, weight: .medium))
                        .frame(width: 28, height: 40)
                }
                .buttonStyle(.plain).foregroundStyle(accent)
                .disabled(uploadingAttachments)
                .accessibilityLabel("Attach file")
                TextField("Message \(recipient)…", text: $messageDraft, axis: .vertical)
                    .accessibilityIdentifier("Message composer")
                    .lineLimit(1...5).font(.system(size: alpha ? 17 : 14)).padding(12)
                    .background(alpha ? AlphaTheme.field : RelaySurface.secondary, in: RoundedRectangle(cornerRadius: alpha ? 24 : 10))
                    .focused($messageFocused)
                    .submitLabel(.send)
                    .onSubmit { sendDraft(to: agent) }
                if messageFocused {
                    Button { messageFocused = false } label: {
                        Image(systemName: "keyboard.chevron.compact.down")
                    }.buttonStyle(.plain).accessibilityLabel("Hide keyboard")
                }
                Button { sendDraft(to: agent) } label: {
                    Image(systemName: "arrow.up").font(.system(size: 15, weight: .bold)).frame(width: 26, height: 26)
                }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(alpha ? .circle : .automatic)
                .tint(alpha ? Color.white : accent)
                .foregroundStyle(alpha ? Color.black : Color.white)
                .accessibilityLabel("Send message")
                .disabled(uploadingAttachments || (messageDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && uploadedAttachments.isEmpty))
            }.padding(14)
        }
        .fileImporter(isPresented: $showFileImporter, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            switch result {
            case .success(let urls):
                // Open every picked file's sandbox access now, while the picker
                // grant is fresh; later files would otherwise fail to open after
                // the first upload's awaits.
                let scoped = urls.filter { $0.startAccessingSecurityScopedResource() }
                attachmentUploadTask?.cancel()
                let upload = attachmentUploadState.begin(for: agent.id)
                attachmentUploadTask = Task {
                    defer { scoped.forEach { $0.stopAccessingSecurityScopedResource() } }
                    await uploadFiles(urls, for: agent, upload: upload)
                }
            case .failure(let failure): client.reportFailure(failure)
            }
        }
    }
    /// A posted image as a picture (`AttachmentPreview.showsPicture`); any
    /// other file, or an image that cannot be shown, as the download button.
    @ViewBuilder
    private func attachmentView(_ attachment: RelayAttachment) -> some View {
        if AttachmentPreview.showsPicture(attachment) {
            AttachmentPicture(attachment: attachment, context: attachmentPictureContext) {
                attachmentButton(attachment)
            }
        } else {
            attachmentButton(attachment)
        }
    }
    private var attachmentPictureContext: AttachmentPictureContext {
        let client = client
        let openURL = openURL
        return AttachmentPictureContext(
            store: client.attachmentImages,
            generation: client.sessionGeneration,
            resolve: { try await client.downloadURL(for: $0) },
            open: { attachment in Self.openAttachment(attachment, client: client, openURL: openURL) })
    }
    /// Opens a posted file's download URL, unless the identity session
    /// changed while the URL was asked for.
    @MainActor private static func openAttachment(_ attachment: RelayAttachment, client: RelayClient, openURL: OpenURLAction) {
        let generation = client.sessionGeneration
        Task {
            do {
                let url = try await client.downloadURL(for: attachment)
                guard generation == client.sessionGeneration else { return }
                openURL(url)
            } catch is CancellationError {
            } catch {
                if generation == client.sessionGeneration { client.reportFailure(error) }
            }
        }
    }
    private func attachmentButton(_ attachment: RelayAttachment) -> some View {
        Button {
            Self.openAttachment(attachment, client: client, openURL: openURL)
        } label: {
            attachmentLabel(attachment, downloadable: true)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Download attachment \(attachment.filename)")
    }
    private func attachmentLabel(_ attachment: RelayAttachment, downloadable: Bool) -> some View {
            HStack(spacing: 8) {
                Image(systemName: attachment.contentType.hasPrefix("image/") ? "photo" : "doc")
                VStack(alignment: .leading, spacing: 2) {
                    Text(attachment.filename).font(.system(size: 12, weight: .medium)).lineLimit(1)
                    Text(ByteCountFormatter.string(fromByteCount: Int64(attachment.sizeBytes), countStyle: .file))
                        .font(.system(size: 10)).foregroundStyle(.secondary)
                }
                if downloadable { Image(systemName: "arrow.down.circle").font(.system(size: 13)) }
            }
            .foregroundStyle(accent).frame(maxWidth: .infinity, alignment: .leading)
            .padding(9).background(RelaySurface.background.opacity(0.55), in: RoundedRectangle(cornerRadius: 8))
    }
    /// Drops staged files and stops any upload still running for them, so a
    /// conversation, page or account switch starts with an idle composer.
    private func discardStagedAttachments() {
        attachmentUploadTask?.cancel()
        attachmentUploadTask = nil
        attachmentUploadState.invalidate()
        uploadedAttachments = []
    }
    private func uploadFiles(_ urls: [URL], for agent: RelayAgent,
                             upload: AttachmentUploadState.Token) async {
        // Only the upload the composer is waiting on may touch its state; a
        // cancelled or superseded one must not add files or clear the spinner.
        let current = {
            attachmentUploadState.isCurrent(upload) && !Task.isCancelled && selected?.id == agent.id
        }
        guard current() else { return }
        defer {
            if attachmentUploadState.finish(upload) {
                attachmentUploadTask = nil
            }
        }
        for url in urls {
            do {
                let attachment = try await client.uploadAttachment(from: url)
                guard current() else { return }
                uploadedAttachments.append(attachment)
            } catch {
                if current(), !(error is CancellationError) { client.reportFailure(error) }
                return
            }
        }
    }
    /// The card for an agent's question in its DM, or nil to keep the bubble.
    private func questionCard(_ message: RelayMessage, at index: Int, in agent: RelayAgent) -> AnyView? {
        guard agent.source != .channel,
              let question = RelayQuestionParser.parse(message.text, sender: message.sender,
                                                       mine: message.mine, chatAgent: agent.name) else { return nil }
        let messages = client.messages.map {
            RelayQuestionState.Message(text: $0.text, mine: $0.mine, sender: $0.sender, createdAt: $0.createdAt,
                                       id: $0.hasServerID ? $0.id : "")
        }
        let pending = shownPending(for: agent).map {
            RelayQuestionState.PendingAnswer(text: $0.text, failed: $0.state == .failed, accepted: $0.state == .sent)
        }
        let accepted = acceptedQuestionAnswers["\(agent.id)|\(question.ref.lowercased())"]
        let sentAt = message.createdAt
        return AnyView(HStack {
            QuestionCardView(question: question, expiresAt: question.expiresAt(sentAt: sentAt), state: { now in
                RelayQuestionState.state(for: question, at: index, in: messages, chatAgent: agent.name,
                                         pending: pending, accepted: accepted, sentAt: sentAt, now: now)
            }, accent: accent) { line in
                sendQuestionAnswer(line, to: agent)
            }
            Spacer(minLength: 24)
        }.id(MobileChatScrollTarget.message(message.id)))
    }
    /// A card's answer goes the way a typed message does: a pending bubble,
    /// one POST, a visible failure and a tap to retry. Only to `agent`, the
    /// agent whose question it is, as the person.
    private func sendQuestionAnswer(_ line: String, to agent: RelayAgent) {
        guard selected?.id == agent.id else { return }
        let message = outgoing.begin(agentID: agent.id, text: line, attachments: [],
                                     history: client.historyLoaded(for: agent) ? historyRows : nil)
        post(message, to: agent)
    }
    private func sendDraft(to agent: RelayAgent) {
        let draft = messageDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        let attachments = uploadedAttachments
        // The keyboard's return key reaches here too, so wait for the pick to
        // finish uploading instead of sending only the files that are done.
        guard !attachmentUploadState.isUploading(for: agent.id),
              !draft.isEmpty || !attachments.isEmpty else { return }
        let text = draft.isEmpty ? "Shared \(attachments.count) attachment\(attachments.count == 1 ? "" : "s")." : draft
        messageDraft = ""
        uploadedAttachments = []
        // Rows read before the send are known to predate it only once the
        // conversation's history has loaded; until then, nothing is.
        let message = outgoing.begin(agentID: agent.id, text: text, attachments: attachments,
                                     history: client.historyLoaded(for: agent) ? historyRows : nil)
        post(message, to: agent)
    }
    /// POSTs one attempt of an outgoing message, once. A failure is shown on
    /// its bubble and only a tap sends it again; an attempt still unanswered
    /// after the confirmation timeout is shown as failed rather than left
    /// "Sending…"; an accepted bubble leaves after `sentRetention` even if
    /// history never shows its row.
    private func post(_ message: OutgoingMessage, to agent: RelayAgent) {
        let attempt = message.attempt
        let timers = OutgoingTimers()
        Task {
            await timers.expireWhenUnanswered(message.id, attempt: attempt) { change in change(&outgoing) }
        }
        Task {
            let outcome = await client.send(message.text, attachments: message.attachments, to: agent,
                                            idempotencyKey: message.id)
            #if DEBUG
            MobileHandoffFixture.trace("composer received send result: \(outcome)")
            #endif
            outgoing.finish(message.id, attempt: attempt, outcome: outcome)
            if case .accepted(let messageID) = outcome, let ref = RelayQuestionState.answeredRef(message.text) {
                // The first tap's time and the send's identity, not the
                // moment this POST (perhaps a replay) returned.
                acceptedQuestionAnswers["\(agent.id)|\(ref)"] = RelayQuestionState.AcceptedAnswer(
                    sentAt: message.createdAt, messageID: messageID, earlierRowIDs: message.earlierRowIDs)
            }
            #if DEBUG
            QuestionCardFixture.note("post finished outcome=\(outcome) selected=\(selected?.id ?? "nil") agent=\(agent.id) history=[\(historyRows.map(\.id).joined(separator: ", "))]")
            #endif
            if selected?.id == agent.id { outgoing.reconcile(agentID: agent.id, with: historyRows) }
            #if DEBUG
            QuestionCardFixture.note("post reconciled after=[\(outgoing.all.map(QuestionCardFixture.describe).joined(separator: ", "))]")
            #endif
            #if DEBUG
            MobileHandoffFixture.trace("composer reconciled pending: \(outgoing.all.filter { $0.id == message.id }.count); history: \(client.messages.count)")
            #endif
            if case .accepted = outcome {
                await timers.settleWhenAccepted(message.id) { change in change(&outgoing) }
            }
        }
    }
    /// A tap on a failed bubble. History is read first, so a message Relaycast
    /// applied before its answer was lost is not sent a second time; a second
    /// tap while this one runs sends nothing.
    private func retry(_ id: String, to agent: RelayAgent) {
        Task {
            await OutgoingRetryTap.run(loadHistory: {
                await client.loadHistory(for: agent, reportsErrors: false)
                guard selected?.id == agent.id else { return nil }
                return historyRows
            }, decide: { history in
                outgoing.retry(id, history: history)
            }, post: { message in
                post(message, to: agent)
            })
        }
    }
    private var terminalComposer: some View {
        HStack(spacing: 10) {
            TextField("Type a command or instruction", text: $commandDraft)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .focused($commandFocused)
                .onSubmit { submitCommand() }
            if commandFocused {
                Button { commandFocused = false } label: {
                    Image(systemName: "keyboard.chevron.compact.down")
                }.buttonStyle(.plain).accessibilityLabel("Hide keyboard").accessibilityIdentifier("Hide keyboard inline")
            }
            Button("Send") { submitCommand() }.disabled(commandDraft.isEmpty)
        }.padding(12).background(RelaySurface.secondary)
    }
    private func submitCommand() {
        let text = commandDraft
        guard !text.isEmpty else { return }
        commandDraft = ""
        Task { await client.terminalInput(text) }
    }
    private var selectedSpawnNode: RelaySpawnNode? {
        client.spawnNodes.first { $0.name == spawnNodeName }
    }
    private var spawnProjectsOnNode: [SavedSpawnProject] {
        savedSpawnProjects.filter { $0.node == spawnNodeName }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
    }
    /// Folders the chosen machine reports, minus those already saved there.
    private var spawnFolderSuggestions: [SpawnFolderSuggestion] {
        SpawnFolderSuggestions.suggestions(for: spawnNodeName, in: client.spawnNodes,
                                           saved: spawnProjectsOnNode.map(\.path))
    }
    private var selectedSpawnProject: SavedSpawnProject? {
        spawnProjectsOnNode.first { $0.id == spawnProjectID }
    }
    private var spawnProjectsKey: String {
        "relay.spawnProjects.\(client.cloudWorkspaceID ?? "local")"
    }
    private static let localSpawnProjectsKey = "relay.spawnProjects.local"
    /// Projects saved before the workspace was known were stored under the
    /// local key; adopt them once the workspace is known so they don't vanish.
    private func loadSpawnProjects() -> [SavedSpawnProject] {
        let defaults = UserDefaults.standard
        let decode = { (key: String) in
            defaults.data(forKey: key).flatMap { try? JSONDecoder().decode([SavedSpawnProject].self, from: $0) } ?? []
        }
        var projects = decode(spawnProjectsKey)
        if spawnProjectsKey != Self.localSpawnProjectsKey {
            let local = decode(Self.localSpawnProjectsKey)
            if !local.isEmpty {
                projects += local.filter { project in
                    !projects.contains { $0.node == project.node && $0.path == project.path }
                }
                if let data = try? JSONEncoder().encode(projects) { defaults.set(data, forKey: spawnProjectsKey) }
                defaults.removeObject(forKey: Self.localSpawnProjectsKey)
            }
        }
        return projects
    }
    private var newProjectPathProblem: String? {
        SpawnProjectPath.problem(newProjectPath, node: spawnNodeName)
    }
    private func saveSpawnProjects() {
        guard let data = try? JSONEncoder().encode(savedSpawnProjects) else { return }
        UserDefaults.standard.set(data, forKey: spawnProjectsKey)
    }
    private func addSpawnProject() {
        let name = newProjectName.trimmingCharacters(in: .whitespacesAndNewlines)
        let path = newProjectPath.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, path.hasPrefix("/"), !path.contains("\n") else {
            spawnNotice = "Enter a project name and its absolute folder path on \(spawnNodeName)."
            return
        }
        if let existing = spawnProjectsOnNode.first(where: { $0.path == path }) {
            spawnProjectID = existing.id
        } else {
            let project = SavedSpawnProject(id: UUID().uuidString, node: spawnNodeName, name: name, path: path)
            savedSpawnProjects.append(project)
            spawnProjectID = project.id
            saveSpawnProjects()
        }
        newProjectName = ""
        newProjectPath = ""
        addingSpawnProject = false
        spawnNotice = nil
    }
    private func openSpawn() {
        savedSpawnProjects = loadSpawnProjects()
        spawnNodeName = client.spawnNodes.first?.name ?? ""
        spawnHarness = client.spawnNodes.first?.harnesses.first ?? ""
        spawnProjectID = savedSpawnProjects.first { $0.node == spawnNodeName }?.id ?? ""
        spawnName = ""
        spawnTask = ""
        addingSpawnProject = false
        newProjectName = ""
        newProjectPath = ""
        spawnAccepted = false
        spawnNotice = nil
        showSpawn = true
        Task { await client.refresh() }
    }
    private func spawnSymbol(_ harness: String) -> String {
        switch harness {
        case "codex": "chevron.left.forwardslash.chevron.right"
        case "claude": "sparkles"
        case "opencode": "curlybraces"
        case "muse": "music.note"
        case "grok": "bolt.fill"
        case "gemini": "diamond.fill"
        case "devin": "hammer.fill"
        default: "cpu"
        }
    }
    private func spawnHarnessCard(_ harness: String) -> some View {
        let selected = spawnHarness == harness
        let artwork = artworkName(for: harness)
        return Button { spawnHarness = harness } label: {
            VStack(spacing: 9) {
                Group {
                    if artwork.isEmpty {
                        Image(systemName: spawnSymbol(harness))
                            .font(.system(size: 23, weight: .medium))
                    } else if ["grok", "cursor", "opencode", "openai", "muse"].contains(harness) {
                        Image(artwork).resizable().renderingMode(.template).scaledToFit()
                    } else {
                        Image(artwork).resizable().scaledToFit()
                    }
                }.frame(width: 28, height: 28)
                Text(harness.capitalized).font(.subheadline.weight(.semibold))
            }
            .frame(width: 96, height: 78)
            .foregroundStyle(selected ? accent : Color.primary)
            .background(selected ? accent.opacity(0.13) : RelaySurface.secondary,
                        in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12)
                .stroke(selected ? accent : Color.clear, lineWidth: 1.5))
        }.buttonStyle(.plain).accessibilityLabel("Start a \(harness) agent")
    }
    /// The form stays up once a machine is chosen or a start is in progress,
    /// even if a refresh briefly returns no machines.
    private var spawnSheetHasMachine: Bool {
        !client.spawnNodes.isEmpty || spawning || !spawnNodeName.isEmpty
    }
    private var spawnSheet: some View {
        NavigationStack {
            Form {
                if !spawnSheetHasMachine {
                    Section {
                        ContentUnavailableView("No machines available", systemImage: "desktopcomputer.trianglebadge.exclamationmark",
                                               description: Text("Connect a machine that can start agents, then refresh."))
                        Button("Refresh machines") { Task { await client.refresh() } }
                    }
                } else {
                    Section("Machine") {
                        Picker("Run on", selection: $spawnNodeName) {
                            ForEach(client.spawnNodes) { node in Text(node.name).tag(node.name) }
                        }
                        .onChange(of: spawnNodeName) { _, _ in
                            if let node = selectedSpawnNode, !node.harnesses.contains(spawnHarness) {
                                spawnHarness = node.harnesses.first ?? ""
                            }
                            spawnProjectID = spawnProjectsOnNode.first?.id ?? ""
                            addingSpawnProject = false
                        }
                        if !spawnNodeName.isEmpty && selectedSpawnNode == nil {
                            Text("\(spawnNodeName) is not available right now. Wait for it to come back or choose another machine.")
                                .font(.caption).foregroundStyle(.red)
                        }
                    }
                    if let node = selectedSpawnNode {
                        Section("Agent type") {
                            ScrollView(.horizontal) {
                                HStack(spacing: 10) {
                                    ForEach(node.harnesses, id: \.self) { harness in
                                        spawnHarnessCard(harness)
                                    }
                                }.padding(.vertical, 5)
                            }.scrollIndicators(.hidden)
                        }
                    }
                    Section {
                        TextField("Name", text: $spawnName)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                        ZStack(alignment: .topLeading) {
                            if spawnTask.isEmpty {
                                Text("What should this agent do?").foregroundStyle(.tertiary)
                                    .padding(.horizontal, 5).padding(.top, 8)
                            }
                            TextEditor(text: $spawnTask).frame(minHeight: 110)
                                .scrollContentBackground(.hidden)
                        }
                    } header: {
                        Text("New agent")
                    } footer: {
                        Text("Use a short, unique name with lowercase letters, numbers, or hyphens.")
                    }
                    Section("Project on this machine") {
                        Picker("Project", selection: $spawnProjectID) {
                            Text("No project").tag("")
                            ForEach(spawnProjectsOnNode) { project in
                                Text(project.name).tag(project.id)
                            }
                        }
                        if let project = selectedSpawnProject {
                            Text(project.path).font(.caption).foregroundStyle(.secondary)
                            Button("Forget this project", role: .destructive) {
                                savedSpawnProjects.removeAll { $0.id == project.id }
                                spawnProjectID = spawnProjectsOnNode.first?.id ?? ""
                                saveSpawnProjects()
                            }
                        } else if spawnProjectsOnNode.isEmpty {
                            Text("Save a folder on \(spawnNodeName) to choose it again when starting agents.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Button(addingSpawnProject ? "Cancel adding project" : "Add project folder") {
                            addingSpawnProject.toggle()
                        }
                        if addingSpawnProject {
                            TextField("Project name", text: $newProjectName)
                            TextField("Absolute folder path on \(spawnNodeName)", text: $newProjectPath)
                                .textInputAutocapitalization(.never).autocorrectionDisabled()
                            if let problem = newProjectPathProblem {
                                Text(problem).font(.caption).foregroundStyle(.red)
                            }
                            Button("Save project") { addSpawnProject() }
                                .disabled(newProjectName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
                                          newProjectPath.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
                                          newProjectPathProblem != nil)
                        }
                        if !spawnFolderSuggestions.isEmpty {
                            Text("Recent folders on \(spawnNodeName)").font(.caption).foregroundStyle(.secondary)
                            ForEach(spawnFolderSuggestions) { suggestion in
                                Button {
                                    newProjectName = suggestion.name
                                    newProjectPath = suggestion.path
                                    addingSpawnProject = true
                                } label: {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(suggestion.name).foregroundStyle(Color.primary)
                                        Text(suggestion.path).font(.caption).foregroundStyle(.secondary)
                                            .lineLimit(1).truncationMode(.head)
                                    }
                                }
                                .accessibilityLabel("Use folder \(suggestion.name)")
                                .accessibilityHint(suggestion.path)
                            }
                        }
                    }
                }
                if let spawnNotice {
                    Section { Text(spawnNotice).foregroundStyle(spawnAccepted ? Color.secondary : Color.red) }
                }
                if spawnSheetHasMachine && !spawnAccepted {
                    Section {
                        Button { startSpawn() } label: {
                            HStack {
                                Spacer()
                                if spawning { ProgressView().padding(.trailing, 7) }
                                Text(spawning ? "Starting agent…" : "Start agent")
                                Spacer()
                            }
                        }
                        .disabled(spawning || selectedSpawnNode == nil || spawnHarness.isEmpty || spawnName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
                                  spawnTask.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    } footer: {
                        if spawning {
                            Text("Waiting for \(spawnNodeName) to confirm the agent is running. This can take up to 2 minutes.")
                        }
                    }
                }
            }
            .navigationTitle("New agent")
            .toolbar { Button(spawnAccepted ? "Done" : "Cancel") { showSpawn = false }.disabled(spawning) }
            .keyboardDismissToolbar()
            .scrollDismissesKeyboard(.interactively)
            .onAppear {
                if spawnNodeName.isEmpty { spawnNodeName = client.spawnNodes.first?.name ?? "" }
                if spawnHarness.isEmpty { spawnHarness = selectedSpawnNode?.harnesses.first ?? "" }
            }
            .onChange(of: client.spawnNodes) { _, nodes in
                // A node can drop out of one refresh and return in the next;
                // keep the person's choice rather than switching machines.
                if spawnNodeName.isEmpty {
                    spawnNodeName = nodes.first?.name ?? ""
                    spawnHarness = nodes.first?.harnesses.first ?? ""
                    spawnProjectID = spawnProjectsOnNode.first?.id ?? ""
                }
            }
        }
        .frame(minWidth: sheetMinWidth(380), minHeight: 550)
        .interactiveDismissDisabled(spawning)
    }
    private func forkSheet(_ source: RelayAgent) -> some View {
        SessionForkSheet(client: client, source: source, name: $forkName, task: $forkTask,
                         forking: $forking, accepted: $forkAccepted, notice: $forkNotice) {
            HStack(spacing: 11) {
                avatar(source, size: 38)
                VStack(alignment: .leading, spacing: 3) {
                    agentName(source, font: .subheadline.weight(.medium), machineFont: .caption2)
                    let title = source.sessionTitle.isEmpty ? source.objective : source.sessionTitle
                    if !title.isEmpty {
                        Text(title).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                    }
                }
            }
        } start: {
            startFork(source)
        } close: {
            forkSource = nil
        }
    }
    private func startFork(_ source: RelayAgent) {
        guard !forking else { return }
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        forking = true
        forkNotice = nil
        let name = forkName.trimmingCharacters(in: .whitespacesAndNewlines)
        let task = forkTask
        Task {
            do {
                let (outcome, node) = try await client.forkAgent(source, name: name, task: task)
                switch outcome {
                case .ready, .running:
                    forkSource = nil
                    openForkedAgent(name)
                case .unconfirmed:
                    forkAccepted = true
                    forkNotice = "\(node.name) accepted the fork but has not confirmed that \(name) started. "
                        + "Check Agents in a minute before trying again."
                }
            } catch {
                // A lost reply may already have started the fork. Stop the
                // sheet from sending a second one; a server rejection can be retried.
                if SessionFork.submissionUncertain(error) { forkAccepted = true }
                forkNotice = UserFacingError.message(for: error)
            }
            forking = false
        }
    }
    private func openForkedAgent(_ name: String) {
        let agent = client.relayAgents.first { $0.name == name }
            ?? client.fleetAgents.first { $0.name == name }
            ?? RelayAgent.recipient(name, in: client.relayAgents)
        page = .agents
        search = ""
        selectAgent(agent)
        phonePath = [MobileConversationRoute(agent: agent)]
    }
    private func startSpawn() {
        guard let node = selectedSpawnNode, !spawning else { return }
        // Hide the keyboard so the progress and any error below are visible.
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        spawning = true
        spawnNotice = nil
        let name = spawnName.trimmingCharacters(in: .whitespacesAndNewlines)
        let project = selectedSpawnProject
        let harness = spawnHarness
        let task = spawnTask
        Task {
            do {
                switch try await client.spawnAgent(on: node, harness: harness, name: name,
                                                   task: task, workingDirectory: project?.path ?? "",
                                                   projectName: project?.name) {
                case .ready, .running:
                    showSpawn = false
                    switchPage(.agents)
                    search = name
                case .unconfirmed:
                    spawnAccepted = true
                    spawnNotice = "\(node.name) accepted the request but has not confirmed that \(name) started. "
                        + "Check Agents in a minute before trying again."
                }
            } catch {
                spawnNotice = UserFacingError.message(for: error)
            }
            spawning = false
        }
    }
    private enum AccountLinks {
        static let privacy = URL(string: RelaySite.current.origin + "/privacy")!
        static let support = URL(string: RelaySite.current.origin + "/support")!
        // Release blocker until Cloud deploys and verifies this direct deletion page.
        // Opened in the app (Settings > Delete account), not in Safari.
        static let deletion = URL(string: RelaySite.current.origin + "/cloud/account/delete")!
    }

    private var signIn: some View {
        VStack(spacing: 18) {
            Image("BrandMark").resizable().scaledToFit().frame(width: 92, height: 75)
            Text("Agent Relay").font(.largeTitle.bold())
            Text("Sign in to your Agent Relay workspace to reach agents and messages anywhere.")
                .foregroundStyle(.secondary).multilineTextAlignment(.center)
            if let url = client.verificationURL {
                // Sign-in and sign-up stay in the app (App Review guideline 4).
                Button("Continue sign-in") { webSignIn.open(url) }.buttonStyle(.borderedProminent)
                if !client.userCode.isEmpty { Text(client.userCode).font(.title2.monospaced().bold()).accessibilityIdentifier("Cloud sign-in code") }
                Text(client.signInStatus).font(.caption).foregroundStyle(.secondary)
            } else {
                Button(client.busy ? "Starting…" : "Sign in") { Task { await client.beginSignIn() } }
                    .buttonStyle(.borderedProminent).disabled(client.busy)
            }
            HStack {
                Link("Privacy policy", destination: AccountLinks.privacy)
                Link("Support", destination: AccountLinks.support)
            }.font(.footnote)
        }.frame(maxWidth: 380).frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(25).background(RelaySurface.secondary)
    }
    private var settings: some View {
        NavigationStack { settingsContent }
            .frame(minWidth: sheetMinWidth(420), minHeight: 320)
    }
    @ViewBuilder private var settingsContent: some View {
        #if RELAY_STAGING
        AlphaSettingsView(client: client, privacyURL: AccountLinks.privacy, supportURL: AccountLinks.support,
                          reconnect: { Task { await client.checkConnection() } },
                          logOut: { Task { await client.signOut(); showSettings = false } },
                          enableSummaries: {
                              Task {
                                  if client.hasSavedCloudCredential { await client.resumePendingSignIn() }
                                  else { await client.beginSignIn() }
                              }
                          },
                          continueSignIn: { if let url = client.verificationURL { webSignIn.open(url) } },
                          deleteAccount: { showAccountDeletion = true })
            .toolbar(showSettings ? .visible : .hidden, for: .navigationBar)
            .toolbar { if showSettings { Button("Done") { showSettings = false } } }
            .sheet(isPresented: $showAccountDeletion) {
                InAppSafariPage(url: AccountLinks.deletion) { showAccountDeletion = false }
                    .ignoresSafeArea()
            }
        #else
        legacySettingsContent
        #endif
    }
    private var legacySettingsContent: some View {
        Form {
            Section("Connection") {
                #if RELAY_STAGING
                LabeledContent("Environment", value: "Staging Alpha")
                #endif
                LabeledContent("Status", value: client.connected ? "Connected" : "Offline")
                Button("Reconnect") { Task { await client.checkConnection() } }
                Button("Sign out", role: .destructive) { Task { await client.signOut(); showSettings = false } }
            }
            Section("Account") {
                Link("Privacy policy", destination: AccountLinks.privacy)
                Link("Support", destination: AccountLinks.support)
                NavigationLink("Open-source licenses") {
                    ScrollView {
                        if let url = Bundle.main.url(forResource: "ThirdPartyNotices", withExtension: "txt"),
                           let notices = try? String(contentsOf: url, encoding: .utf8) {
                            Text(notices).font(.footnote).textSelection(.enabled).padding()
                        } else {
                            Text("License information is unavailable.").padding()
                        }
                    }.navigationTitle("Open-source licenses")
                }
                // Cloud's deletion page, in the app (App Review guideline 5.1.1(v)).
                Button("Delete account", role: .destructive) { showAccountDeletion = true }
                    .foregroundStyle(.red)
            }
            Section("Session summaries") {
                LabeledContent("Cloud access", value: client.canLoadSummaries ? "Enabled" : "Needs approval")
                if !client.canLoadSummaries {
                    if let url = client.verificationURL {
                        Button("Continue sign-in") { webSignIn.open(url) }
                        if !client.userCode.isEmpty { Text(client.userCode).font(.caption.monospaced().bold()) }
                        Text(client.signInStatus).font(.caption).foregroundStyle(.secondary)
                    } else {
                        Button(client.busy ? "Starting…" : client.hasSavedCloudCredential ? "Finish Cloud sign-in" : "Enable summaries") {
                            Task {
                                if client.hasSavedCloudCredential { await client.resumePendingSignIn() }
                                else { await client.beginSignIn() }
                            }
                        }.disabled(client.busy)
                    }
                }
            }
            Section {
                Text("Agent Relay Mobile connects directly to Relaycast. An internet connection is required.")
                    .foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Settings")
        .toolbar { if showSettings { Button("Done") { showSettings = false } } }
        .sheet(isPresented: $showAccountDeletion) {
            InAppSafariPage(url: AccountLinks.deletion) { showAccountDeletion = false }
                .ignoresSafeArea()
        }
    }
    private func compose() -> some View {
        NavigationStack {
            Form {
                TextField("Agent name or Relay address", text: $newRecipient)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Open conversation") {
                    let endpoint = newRecipient.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "^@", with: "", options: .regularExpression)
                    guard !endpoint.isEmpty else { return }
                    let agent = RelayAgent.recipient(endpoint, in: client.relayAgents + client.conversations)
                    page = .messages; showCompose = false; newRecipient = ""
                    selectAgent(agent)
                    phonePath = [MobileConversationRoute(agent: agent)]
                    #if RELAY_STAGING
                    alphaPage = .sessions
                    #endif
                }.disabled(newRecipient.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .navigationTitle("New message")
            .toolbar { Button("Cancel") { showCompose = false } }
            .keyboardDismissToolbar()
        }.frame(minWidth: sheetMinWidth(420), minHeight: 260)
    }
    /// iPad form sheets keep their width; on iPhone a sheet fills the screen,
    /// and a fixed minimum wider than the screen pushes its content off it.
    private func sheetMinWidth(_ width: CGFloat) -> CGFloat? {
        horizontalSizeClass == .compact ? nil : width
    }
}

/// The Agent Relay lockup at the leading end of the iPhone header. It is a
/// title, not a control: from iOS 26 the bar draws a Liquid Glass capsule
/// behind every toolbar item, and that capsule pads the lockup and moves it off
/// the bar's leading edge and out of line with the trailing buttons. Hiding the
/// shared background lays it out flat, as on earlier iOS versions.
private struct WorkspaceLogoToolbar: ViewModifier {
    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 26, *) {
            content.toolbar {
                ToolbarItem(placement: .topBarLeading) { lockup }
                    .sharedBackgroundVisibility(.hidden)
            }
        } else {
            content.toolbar {
                ToolbarItem(placement: .topBarLeading) { lockup }
            }
        }
    }

    private var lockup: some View {
        Image("BrandMark").resizable().scaledToFit().frame(width: 27, height: 22)
            .accessibilityLabel("Agent Relay")
            .accessibilityIdentifier("Workspace logo")
    }
}
