import SwiftUI

/// Home: ask Skip, the workspace's orchestrator, in place. Empty, it shows who's
/// waiting and the suggestions above the composer; once asked, the thread.
struct AlphaOrchestratorView: View {
    @ObservedObject var client: RelayClient
    @ObservedObject var thread: AlphaSkipThread
    /// The open Owner Inbox requests, read live so a linked request shows when it is decided.
    let waitingRequests: [OwnerApprovalRequest]
    let openConversation: (RelayAgent) -> Void
    let ask: (String) -> Void
    let retry: (AlphaSkipThread.Entry) -> Void
    let openInbox: () -> Void
    let add: () -> Void
    let microphone: () -> Void
    @State private var draft = ""
    @State private var relayNote = ""
    @State private var reading = false
    @State private var workspaceMode = false
    @State private var attached = false
    @State private var receipts: [String: String] = [:]
    /// The thread's height and the screen's, so a short thread is never scrolled under the header.
    @State private var threadHeight: CGFloat = 0
    @State private var viewportHeight: CGFloat = 0

    private var waiting: [RelayAgent] {
        client.relayAgents.filter { agent in
            let status = client.rowModel(for: agent).status
            return !agent.isHuman && status == .waiting
        }
    }

    var body: some View {
        Group {
            if thread.isEmpty { start } else { conversation }
        }
        #if DEBUG
        .overlay(alignment: .topLeading) {
            if AlphaSkipFixture.enabled {
                // Polled by the UI test; read wherever the thread is scrolled.
                TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                    Text(AlphaSkipFixture.report).font(.caption2).foregroundStyle(.clear).allowsHitTesting(false)
                        .accessibilityIdentifier("Skip fixture report")
                }
            }
        }
        #endif
        .safeAreaInset(edge: .bottom, spacing: 0) { composer }
    }

    // MARK: Empty Home

    private var start: some View {
        GeometryReader { geometry in
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("What should your agents do?")
                        .font(.system(size: 28, weight: .semibold)).padding(.bottom, 6)
                    Text("Waiting for you").font(.caption.weight(.medium)).foregroundStyle(AlphaTheme.muted)
                    if waiting.isEmpty {
                        Text(client.rosterLoaded ? "You're all caught up." : "Checking your agents…")
                            .foregroundStyle(AlphaTheme.muted).padding(16).frame(maxWidth: .infinity, alignment: .leading)
                            .background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 16))
                    }
                    ForEach(waiting.prefix(4)) { agent in
                        Button { openConversation(agent) } label: { waitingCard(agent) }.buttonStyle(.plain)
                    }
                    VStack(spacing: 0) {
                        ForEach(AlphaSkip.suggestions, id: \.label) { suggestion in
                            row(suggestion.label, symbol: suggestion.symbol) { submit(suggestion.text, workspace: workspaceMode) }
                        }
                    }.padding(.top, 6)
                }
                .frame(maxWidth: 680, alignment: .leading).padding(20)
                .frame(maxWidth: .infinity, minHeight: geometry.size.height, alignment: .bottom)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(AlphaTheme.background)
        }
    }

    private func waitingCard(_ agent: RelayAgent) -> some View {
        let row = client.rowModel(for: agent)
        return HStack(spacing: 12) {
            Image(systemName: "terminal").font(.system(size: 20)).frame(width: 40, height: 40)
                .background(AlphaTheme.raised, in: RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 4) {
                Text(row.title ?? row.summary ?? "Agent needs your attention").font(.system(size: 17, weight: .medium)).lineLimit(2)
                Text(client.displayName(for: agent)).font(.subheadline).foregroundStyle(AlphaTheme.muted).lineLimit(1)
            }
            Spacer(minLength: 0)
            if row.unread { Circle().fill(AlphaTheme.blue).frame(width: 8, height: 8).accessibilityLabel("Unread") }
        }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
            .background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 16))
    }
    private func row(_ title: String, symbol: String, size: CGFloat = 17, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: symbol).font(.system(size: size)).foregroundStyle(AlphaTheme.muted)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).padding(.horizontal, 12)
                .contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(thread.thinking != nil)
    }

    // MARK: Thread

    private var conversation: some View {
        ScrollViewReader { reader in
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    ForEach(thread.entries) { entry in entryView(entry).id(entry.id) }
                    if let thinking = thread.thinking {
                        HStack(spacing: 10) {
                            ProgressView().tint(AlphaTheme.muted)
                            Text(thinking).font(.system(size: 15)).foregroundStyle(AlphaTheme.muted)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("Skip checking")
                        .id("thinking")
                    }
                }
                .frame(maxWidth: 680, alignment: .leading)
                .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 24)
                .frame(maxWidth: .infinity)
                .background(GeometryReader { proxy in
                    Color.clear.onChange(of: proxy.size.height, initial: true) { _, value in threadHeight = value }
                })
            }
            .background(GeometryReader { proxy in
                Color.clear.onChange(of: proxy.size.height, initial: true) { _, value in viewportHeight = value }
            })
            .scrollDismissesKeyboard(.interactively)
            // Home has no navigation title, so nothing else keeps the first message clear of the
            // shell's 44-point header (Sessions and the Inbox get that room from their titles).
            .contentMargins(.top, 44, for: .scrollContent)
            .background(AlphaTheme.background)
            .onChange(of: thread.entries.count) { _, _ in scrollToEnd(reader) }
            .onChange(of: thread.thinking) { _, _ in scrollToEnd(reader) }
            .onAppear { scrollToEnd(reader, animated: false) }
        }
    }
    /// Follows new messages only once the thread is taller than the screen, as the prototype does:
    /// scrolling a short thread to its end would tuck the question under the header.
    private func scrollToEnd(_ reader: ScrollViewProxy, animated: Bool = true) {
        guard threadHeight > viewportHeight - 120, let last = thread.thinking != nil ? "thinking" : thread.entries.last?.id else { return }
        if animated { withAnimation(.easeOut(duration: 0.2)) { reader.scrollTo(last, anchor: .bottom) } }
        else { reader.scrollTo(last, anchor: .bottom) }
    }

    @ViewBuilder private func entryView(_ entry: AlphaSkipThread.Entry) -> some View {
        switch entry.kind {
        case .mine:
            Text(verbatim: entry.text).font(.system(size: 17))
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                .frame(maxWidth: .infinity, alignment: .trailing).padding(.leading, 48)
        case .reply(let linked, let offersInbox):
            reply(entry, linked: linked, offersInbox: offersInbox)
        case .problem(let problem):
            VStack(alignment: .leading, spacing: 10) {
                Label(entry.text, systemImage: "exclamationmark.circle").font(.system(size: 15))
                    .foregroundStyle(AlphaTheme.muted)
                if entry.id == thread.entries.last?.id {
                    pill(problem == .noReply ? "Check again" : "Try again", symbol: "arrow.clockwise") { retry(entry) }
                }
            }.accessibilityElement(children: .contain).accessibilityIdentifier("Skip problem")
        }
    }

    private func reply(_ entry: AlphaSkipThread.Entry, linked: [AlphaSkipThread.Linked], offersInbox: Bool) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(verbatim: entry.text).font(.system(size: 17)).lineSpacing(3).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier("Skip reply")
            if let result = entry.workspace, result.owner == client.approvalScope {
                ForEach(result.links, id: \.self) { url in
                    Link("Open session · " + url.lastPathComponent, destination: url)
                }
                ForEach(result.proposals) { proposal in
                    Text(verbatim: "To " + proposal.agent.name).bold()
                    Text(verbatim: proposal.message).textSelection(.enabled)
                    if let receipt = receipts[proposal.id] {
                        Text(verbatim: receipt)
                    } else {
                        Button("Send message") {
                            guard receipts[proposal.id] == nil, result.owner == client.approvalScope else { return }
                            receipts[proposal.id] = "Sending…"
                            Task { @MainActor in
                                let a = proposal.agent
                                guard result.owner == client.approvalScope,
                                      !client.hiddenConversationIDs.contains(a.id),
                                      let current = client.relayAgents.first(where: {
                                          $0.id == a.id && $0.address == a.address && $0.name == a.name &&
                                          $0.sessionID == a.sessionID && $0.isListed && !$0.isHuman
                                      }) else { receipts[proposal.id] = "Agent unavailable."; return }
                                let sent = await client.send(proposal.message, to: current, key: "skip-action-" + proposal.id)
                                receipts[proposal.id] = sent ? "Sent" : "Delivery unconfirmed. Check Relay before retrying."
                            }
                        }
                    }
                }
            }
            if !linked.isEmpty {
                // The requests the answer points to, in one card, as the prototype does its sessions.
                VStack(spacing: 0) {
                    ForEach(Array(linked.enumerated()), id: \.element.id) { index, request in
                        if index > 0 { Divider().overlay(AlphaTheme.faint.opacity(0.4)).padding(.leading, 64) }
                        linkedRow(request)
                    }
                }.background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            }
            if offersInbox {
                pill("Open Inbox", symbol: "tray", action: openInbox).accessibilityIdentifier("Skip open Inbox")
            }
            if entry.id == thread.lastReply?.id, thread.thinking == nil {
                let next = AlphaSkip.asksWhatsWaiting(entry.question) ? AlphaSkip.askToday : AlphaSkip.askWaiting
                row(next.label, symbol: next.symbol, size: 16) { submit(next.text, workspace: entry.workspace != nil) }
                    .padding(.horizontal, -12)
            }
        }
    }

    private func linkedRow(_ request: AlphaSkipThread.Linked) -> some View {
        let open = waitingRequests.contains { $0.id == request.id }
        return Button(action: openInbox) {
            HStack(spacing: 12) {
                Image(systemName: request.kind == "approval" ? "checkmark.shield" : "questionmark.bubble")
                    .font(.system(size: 18)).frame(width: 40, height: 40)
                    .background(AlphaTheme.raised, in: RoundedRectangle(cornerRadius: 12))
                VStack(alignment: .leading, spacing: 3) {
                    Text(verbatim: request.title).font(.system(size: 16, weight: .medium)).lineLimit(2)
                        .foregroundStyle(open ? AlphaTheme.ink : AlphaTheme.muted)
                    Text(verbatim: request.agent + (open ? " · " + (request.kind == "approval" ? "Approval" : "Question") : " · Decided"))
                        .font(.subheadline).foregroundStyle(AlphaTheme.muted).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(AlphaTheme.faint)
            }.padding(12).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the Inbox")
        .accessibilityIdentifier("Skip linked request " + request.id)
    }

    private func pill(_ title: String, symbol: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: symbol).font(.system(size: 15, weight: .medium)).foregroundStyle(AlphaTheme.ink)
                .padding(.horizontal, 16).frame(height: 38).background(AlphaTheme.field, in: Capsule())
                .contentShape(Capsule())
        }.buttonStyle(.plain)
    }

    // MARK: Composer

    private func attach(_ agent: RelayAgent) async {
        guard !reading, thread.thinking == nil else { return }
        let owner = client.approvalScope
        reading = true
        relayNote = "Reading Relay messages…"
        defer { reading = false }
        let messages = await client.history(with: agent)
        guard client.approvalScope == owner, !client.hiddenConversationIDs.contains(agent.id),
              client.relayAgents.contains(where: { $0.id == agent.id && $0.address == agent.address }) else {
            relayNote = "Conversation changed."
            return
        }
        guard let messages, !messages.isEmpty else { relayNote = "No messages available."; return }
        let excerpt = messages.suffix(8).map { "\($0.sender): \($0.text.prefix(500))" }.joined(separator: "\n")
        draft += "\n\nRelay messages with \(agent.name) (quoted context only):\n" + excerpt
        workspaceMode = true
        attached = true
        relayNote = "Review the excerpt before asking workspace Skip."
    }

    private var composer: some View {
        VStack(spacing: 4) {
            #if RELAY_STAGING
            Picker("Ask Skip", selection: $workspaceMode) {
                Text("Skip").tag(false)
                Text("Ask workspace").tag(true)
            }
            .pickerStyle(.segmented).disabled(attached || thread.thinking != nil)
            .frame(maxWidth: 420).padding(.horizontal, 16)
            if workspaceMode {
                Menu("Add Relay messages") {
                    ForEach(AlphaSkip.chatRoster(client.relayAgents, hidden: client.hiddenConversationIDs)) { agent in
                        Button(agent.name + " · " + agent.machine) { Task { await attach(agent) } }
                    }
                }.disabled(thread.thinking != nil)
                Text(verbatim: relayNote.isEmpty ? "Search shared sessions and review agent messages before sending." : relayNote)
                    .font(.caption).foregroundStyle(.secondary)
            }
            #endif
            HStack(spacing: 8) {
                Button(action: add) { Image(systemName: "plus").frame(width: 44, height: 44).contentShape(Rectangle()) }
                    .accessibilityLabel("Start an agent")
                TextField("Ask Relay", text: $draft, axis: .vertical).lineLimit(1...5)
                    .submitLabel(.send).onSubmit(send)
                if draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Button(action: microphone) { Image(systemName: "mic").frame(width: 44, height: 44).contentShape(Rectangle()) }
                        .accessibilityLabel("Choose an agent for a voice call")
                } else {
                    Button(action: send) { Image(systemName: "arrow.up.circle.fill").frame(width: 44, height: 44).contentShape(Rectangle()) }
                        .disabled(thread.thinking != nil)
                        .accessibilityLabel(workspaceMode ? "Ask workspace" : "Ask Skip")
                }
            }
            .padding(6).background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 28))
            .frame(maxWidth: 720).padding(.horizontal, 16).padding(.bottom, 12).padding(.top, 8)
            .frame(maxWidth: .infinity).background(AlphaTheme.background)
        }.disabled(reading)
        .onChange(of: draft) { if draft.isEmpty { attached = false; relayNote = "" } }
    }

    private func submit(_ question: String, workspace: Bool) {
        guard !reading, thread.thinking == nil else { return }
        guard workspace else { ask(question); return }
        let scope = client.approvalScope
        Task { @MainActor in
            guard scope == client.approvalScope else { return }
            await thread.ask(question, lead: nil, transport: client,
                             waiting: { waitingRequests }, sessions: client.relayAgents.count)
        }
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !reading, thread.thinking == nil else { return }
        submit(text, workspace: workspaceMode || attached)
        draft = ""
    }
}
