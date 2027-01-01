import SwiftUI
import RelayDesktopCore

struct LocalTranscriptView: View {
    @Environment(AppModel.self) private var model
    @State private var transcript: LocalTranscriptModel
    var relay: RelayModel
    var chatActivity: ChatActivity?
    @Environment(\.windowIsVisible) private var windowIsVisible
    @State private var onScreen = false

    init(row: LocalSessionRow, client: CoreClient, relay: RelayModel, chatActivity: ChatActivity? = nil) {
        _transcript = State(initialValue: LocalTranscriptModel(row: row, client: client, relay: relay, followsLocalSession: chatActivity != nil))
        self.relay = relay
        self.chatActivity = chatActivity
    }

    /// The row's session as last read.
    private var session: LocalSession? { transcript.session }

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                if transcript.usesUploadedCopy {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(UploadedChatHistory.title).zoomFont(.caption, weight: .semibold)
                        Text(UploadedChatHistory.detail).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                        Button(UploadedChatHistory.localAction) { Task { await transcript.readLocalTranscript() } }
                            .disabled(transcript.loading)
                    }.zoomPadding(12).frame(maxWidth: .infinity, alignment: .leading)
                }
                TranscriptScroll(transcript: transcript)
                if let chatActivity {
                    chatControls(chatActivity)
                } else if SpawnHandover.joins(session), let registration = session?.registration {
                    Divider().overlay(CloudTheme.border)
                    Text(SpawnHandover.following).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                        .zoomFrame(maxWidth: 760, alignment: .leading).zoomPadding(.horizontal, 32).zoomPadding(.top, 8)
                        .frame(maxWidth: .infinity)
                    SpawnComposer(relay: relay, name: registration.name, address: registration.address)
                }
            }
            if model.showsSessionDetails {
                Divider().overlay(CloudTheme.border)
                LocalSessionSidebar(row: transcript.row, relay: relay, loading: transcript.loading,
                                    refresh: { Task { await transcript.load() } })
                    .zoomFrame(width: 264)
            }
        }
        .background(CloudTheme.background)
        .task {
            transcript.setReadScope { [weak model] in model?.transcriptReadScope }
            await transcript.load()
        }
        .onChange(of: model.transcriptReadScope) {
            transcript.setReadScope { [weak model] in model?.transcriptReadScope }
        }
        // A spawned agent's transcript is followed live while it is shown.
        .onAppear { onScreen = true; transcript.setShown(windowIsVisible) }
        .onDisappear { onScreen = false; transcript.setShown(false) }
        .onChange(of: windowIsVisible) { transcript.setShown(onScreen && $1) }
        // Skip's panel describes the lines shown.
        .onChange(of: transcript.entries.count, initial: true) {
            if model.skipPanel.isEnabled {
                model.skipPanel.transcriptShown(id: transcript.row.id, entries: transcript.entries)
            }
        }
    }

    @ViewBuilder private func chatControls(_ activity: ChatActivity) -> some View {
        if activity == .working {
            Text("Working…").zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                .zoomFrame(maxWidth: 760, alignment: .leading).zoomPadding(.horizontal, 32)
                .frame(maxWidth: .infinity)
        }
        Divider().overlay(CloudTheme.border)
        if model.hiddenSessionIDs.contains(transcript.row.id) {
            Text("Unhide this session to send messages.")
                .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(12)
        } else if activity == .ended {
            Text("This session has ended. Its conversation stays readable here.")
                .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(12)
        } else if let session {
            let registration = session.registration
            if registration != nil || (session.live && relay.workspace != nil) {
                SpawnComposer(relay: relay, name: registration?.alias ?? registration?.name ?? session.suggestedName,
                              address: registration?.address, localSessionID: session.id,
                              chatNote: chatNote(session), isChat: true)
            } else {
                Text(relay.switchHelp(session, presence: relay.presence(of: session)))
                    .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(12)
            }
        }
    }

    private func chatNote(_ session: LocalSession) -> String {
        if let wait = session.deliveryWait, !wait.isEmpty { return wait }
        if !session.live { return "This session can’t take a message right now. What you send waits until it can." }
        if session.registration == nil {
            return "Sending turns on Receive messages for this session, so it joins the relay under its suggested name."
        }
        return "Sent through Agent Relay; it arrives in the session as a message from you."
    }
}

/// The transcript itself: it re-renders only for the transcript's own changes.
struct TranscriptScroll: View {
    var transcript: LocalTranscriptModel
    @State private var position = TranscriptScrollState()
    @State private var userScrolling = false

    var body: some View {
        ScrollViewReader { proxy in
        VStack(spacing: 0) {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                if transcript.groups.isEmpty && transcript.cursor == nil && !transcript.loading && transcript.error == nil {
                    VStack(spacing: 10) {
                        Image(systemName: "text.bubble").zoomFont(size: 28).foregroundStyle(CloudTheme.secondary.opacity(0.7))
                        Text(transcript.usesUploadedCopy ? UploadedChatHistory.unavailable : "No local transcript available").zoomFont(.headline)
                        if !transcript.usesUploadedCopy { Text("This session’s contents are not available on this machine.").foregroundStyle(CloudTheme.secondary) }
                        uploadedCopyAction
                    }.frame(maxWidth: .infinity).zoomPadding(.vertical, 60)
                }
                ForEach(transcript.groups, id: \.first!.id) { entries in
                    TranscriptGroupView(entries: entries, source: transcript.row.source,
                                        tableCellBudgets: transcript.tableBudget.allowances(for: entries),
                                        inChat: transcript.followsLocalSession,
                                        throughRelay: SpawnHandover.transcriptAgent(transcript.session) != nil)
                }
                if let error = transcript.error {
                    VStack(alignment: .leading, spacing: 10) {
                        Label("Couldn’t read this session", systemImage: "exclamationmark.triangle").zoomFont(.headline)
                        Text(error).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).textSelection(.enabled)
                        HStack {
                            Button("Try again") { Task { await transcript.load(more: transcript.cursor != nil) } }
                            uploadedCopyAction
                        }
                    }.zoomPadding(16).frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.orange.opacity(0.07), in: RoundedRectangle(cornerRadius: 10))
                }
                if transcript.loading {
                    HStack(spacing: 10) { ProgressView().controlSize(.small); Text(transcript.usesUploadedCopy ? "Reading uploaded transcript…" : "Reading local transcript…").foregroundStyle(CloudTheme.secondary) }
                        .frame(maxWidth: .infinity).zoomPadding(20)
                }
                Color.clear.zoomFrame(height: 24).id("conversation-end")
            }
            .zoomFrame(maxWidth: 760, alignment: .leading)
            .zoomPadding(.horizontal, 32).zoomPadding(.vertical, 30)
            .frame(maxWidth: .infinity)
        }
        // LazyVStack's changing height cannot also drive native automatic
        // anchors: SwiftUI can keep re-aligning and re-measuring forever.
        // Only the deferred request below moves the scroll position.
        .onScrollPhaseChange { _, phase, context in
            if userScrolling || (phase.isScrolling && phase != .animating) {
                updateUserPosition(atLatest: context.geometry.contentSize.height - context.geometry.visibleRect.maxY < 100)
            }
            userScrolling = phase.isScrolling && phase != .animating
        }
        .task(id: TranscriptScrollRequest(lastEntryID: transcript.entries.last?.id,
                                          loading: transcript.loading, followsLatest: position.followsLatest,
                                          userScrolling: userScrolling)) {
            // Coalesce paginated reads and leave the current view transaction
            // before asking LazyVStack to resolve the end anchor. A newer read
            // or a user scrolling back cancels this request.
            guard !transcript.loading, position.followsLatest, !userScrolling else { return }
            await Task.yield()
            guard !Task.isCancelled, position.followsLatest, !userScrolling else { return }
            proxy.scrollTo("conversation-end", anchor: .bottom)
        }
        // Its own row under the conversation, so it never covers message
        // text. It shows once you scroll back, not while new replies follow.
        if position.showsLatestButton {
            Divider().overlay(CloudTheme.border)
            Button {
                position.jumpToLatest()
                proxy.scrollTo("conversation-end", anchor: .bottom)
            } label: { Label("Latest message", systemImage: "arrow.down") }
                .buttonStyle(CloudControlStyle(height: 28))
                .zoomPadding(.vertical, 8)
                .frame(maxWidth: .infinity)
        }
        }
        }
    }

    @ViewBuilder private var uploadedCopyAction: some View {
        if transcript.canReadUploadedCopy && !transcript.usesUploadedCopy {
            Button(UploadedChatHistory.action) { Task { await transcript.readUploadedCopy() } }
                .disabled(transcript.loading)
        }
    }

    private func updateUserPosition(atLatest: Bool) {
        guard position.atLatest != atLatest || position.followsLatest != atLatest else { return }
        position.update(atLatest: atLatest, userScrolling: true)
    }
}

private struct TranscriptScrollRequest: Equatable {
    let lastEntryID: String?
    let loading: Bool
    let followsLatest: Bool
    let userScrolling: Bool
}

struct TranscriptScrollState {
    private(set) var followsLatest = true
    private(set) var atLatest = true

    mutating func update(atLatest: Bool, userScrolling: Bool) {
        self.atLatest = atLatest
        if userScrolling { followsLatest = atLatest }
    }

    /// Latest message shows only while the reader has scrolled back, never
    /// while a reply's layout briefly leaves the follower short of the end.
    var showsLatestButton: Bool { !followsLatest }

    mutating func jumpToLatest() { followsLatest = true; atLatest = true }
}

func transcriptGroups(_ entries: [LocalTranscriptEntry]) -> [[LocalTranscriptEntry]] {
    var groups: [[LocalTranscriptEntry]] = []
    var seen = Set<String>()
    for entry in entries where entry.kind != "thinking" && seen.insert(entry.id).inserted {
        if isTranscriptTool(entry), let last = groups.last, let first = last.first, isTranscriptTool(first) {
            groups[groups.count - 1].append(entry)
        } else {
            groups.append([entry])
        }
    }
    return groups
}

func isTranscriptContext(_ entry: LocalTranscriptEntry) -> Bool {
    entry.kind == "context" || ["system", "developer"].contains(entry.role)
        || (entry.role == "user" && entry.kind == "text" && entry.text.hasPrefix("# Environment\nYou have been invoked in the following environment:"))
}

private func isTranscriptTool(_ entry: LocalTranscriptEntry) -> Bool {
    entry.kind == "tool_use" || entry.kind == "tool_result" || entry.role == "tool_result"
}

private struct TranscriptGroupView: View {
    let entries: [LocalTranscriptEntry]
    let source: String
    let tableCellBudgets: [String: Int]
    let inChat: Bool
    let throughRelay: Bool
    @State private var expanded = false

    var body: some View {
        if entries.first.map(isTranscriptTool) == true {
            VStack(alignment: .leading, spacing: 8) {
                Button { expanded.toggle() } label: {
                    HStack(spacing: 8) {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right")
                            .zoomFont(size: 9, weight: .semibold)
                        Text("Activity")
                    }.zoomFont(size: 12).zoomPadding(.vertical, 8).contentShape(Rectangle())
                }.buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
                    .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                if expanded {
                    ForEach(entries, id: \.id) { entry in
                        TranscriptEntryView(entry: entry, source: source, tableCellBudget: tableCellBudgets[entry.id] ?? 0,
                                            inChat: inChat, throughRelay: throughRelay)
                    }
                }
            }
        } else {
            ForEach(entries, id: \.id) { entry in
                TranscriptEntryView(entry: entry, source: source, tableCellBudget: tableCellBudgets[entry.id] ?? 0,
                                            inChat: inChat, throughRelay: throughRelay)
            }
        }
    }
}

private struct TranscriptEntryView: View {
    @Environment(AppModel.self) private var model
    let entry: LocalTranscriptEntry
    let source: String
    let tableCellBudget: Int
    let inChat: Bool
    let throughRelay: Bool
    @State private var expanded = false
    @State private var hovering = false
    @FocusState private var copyFocused: Bool
    private var context: Bool { isTranscriptContext(entry) }
    private var activity: Bool { context || entry.kind != "text" || entry.role == "tool_result" }
    private var user: Bool { entry.role == "user" && !activity }
    private var relayMessage: ChatRelayMessage? {
        guard inChat, user else { return nil }
        return ChatRelayMessage(entry.text, throughRelay: throughRelay)
    }
    private var title: String {
        if context { return "System prompt" }
        switch entry.kind {
        case "thinking": return "Thinking"
        case "tool_use": return "Tool call"
        case "tool_result": return "Tool result"
        case "context": return "Session context"
        default: return entry.role == "tool_result" ? "Tool result" : "Session activity"
        }
    }
    private var glyph: String {
        switch entry.kind {
        case "thinking": return "sparkle"
        case "context": return "doc.text"
        default: return "terminal"
        }
    }

    var body: some View {
        if activity {
            VStack(alignment: .leading, spacing: 0) {
                Button { expanded.toggle() } label: {
                    HStack(spacing: 9) {
                        Image(systemName: context ? (expanded ? "chevron.down" : "chevron.right") : glyph)
                        Text(title).fontWeight(.medium)
                        if !expanded && !context {
                            Text(entry.text.replacingOccurrences(of: "\n", with: " "))
                                .lineLimit(1).foregroundStyle(CloudTheme.secondary.opacity(0.7))
                        }
                        Spacer(minLength: 4)
                        if !context { Image(systemName: expanded ? "chevron.down" : "chevron.right").zoomFont(size: 9, weight: .semibold) }
                    }.zoomFont(size: 12).zoomPadding(context ? 4 : 12).contentShape(Rectangle())
                }.buttonStyle(NavButtonStyle(kind: .icon))
                    .help(expanded ? "Collapse \(title.lowercased())" : "Expand \(title.lowercased())")
                    .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                if expanded {
                    Divider().hidden().overlay(CloudTheme.border).zoomPadding(.horizontal, 12)
                    HStack { Spacer(); copyButton }.zoomPadding(.horizontal, 8).zoomPadding(.top, 4)
                    if entry.kind == "thinking" {
                        ChatMarkdownView(entry.text, tableCellBudget: tableCellBudget).textSelection(.enabled).zoomPadding(14)
                    } else {
                        ScrollView(.horizontal) {
                            Text(entry.text.isEmpty ? "No text recorded." : entry.text)
                                .zoomFont(size: 11.5, design: .monospaced).textSelection(.enabled)
                                .fixedSize(horizontal: true, vertical: false)
                        }.zoomPadding(14)
                    }
                    truncation
                }
            }.background(context ? .clear : CloudTheme.card, in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(context ? .clear : CloudTheme.border))
        } else if entry.imagePath != nil && entry.text.isEmpty {
            attachment
        } else {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    if user {
                        PersonAvatar(name: model.accountName ?? "You", url: model.accountAvatarURL.flatMap(URL.init(string:)), size: 24)
                    } else { AgentIconView(source: source, size: 16) }
                    Text(user ? model.accountName ?? "You" : source.lowercased() == "claude" ? "Claude Code" : AgentIconView.name(for: source)).zoomFont(size: 12, weight: .semibold)
                        .foregroundStyle(CloudTheme.secondary)
                    Text(Date(timeIntervalSince1970: Double(entry.timestampMs) / 1000), style: .time)
                        .zoomFont(size: 10).foregroundStyle(CloudTheme.secondary.opacity(0.7))
                    Spacer()
                    copyButton.opacity(hovering || copyFocused ? 1 : 0)
                }
                if let relayMessage {
                    Text(relayMessage.label).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                }
                if entry.imagePath != nil { attachment }
                if !entry.text.isEmpty || entry.imagePath == nil {
                    let text = relayMessage?.body ?? entry.text
                    ChatMarkdownView(text.isEmpty ? "No text recorded." : text, conversation: true, tableCellBudget: tableCellBudget).textSelection(.enabled)
                }
                truncation
            }
            .zoomPadding(.horizontal, user ? 20 : 0).zoomPadding(.vertical, user ? 12 : 0)
            .background(user ? CloudTheme.muted.opacity(0.6) : .clear, in: RoundedRectangle(cornerRadius: 16))
            .zoomPadding(.leading, user ? 48 : 0)
            .onHover { hovering = $0 }
        }
    }

    private var attachment: some View {
        VStack(alignment: .leading, spacing: 12) {
            Button { expanded.toggle() } label: {
                HStack(spacing: 8) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").zoomFont(size: 9, weight: .semibold)
                    Text("Attached image")
                }.zoomFont(size: 12).zoomPadding(.vertical, 4).contentShape(Rectangle())
            }.buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
                .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            if expanded {
                if let path = entry.imagePath, let image = NSImage(contentsOfFile: path) {
                    Image(nsImage: image).resizable().aspectRatio(contentMode: .fit)
                        .zoomFrame(maxWidth: 640, maxHeight: 480)
                        .clipShape(RoundedRectangle(cornerRadius: 8)).accessibilityLabel("Attached image")
                } else { Text("Image unavailable").foregroundStyle(CloudTheme.secondary) }
            }
        }
    }

    private var copyButton: some View {
        Button {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(relayMessage?.body ?? entry.text, forType: .string)
        } label: {
            Image(systemName: "doc.on.doc").zoomFont(size: 10).zoomFrame(width: 26, height: 24)
        }.buttonStyle(NavButtonStyle(kind: .icon)).help("Copy message").accessibilityLabel("Copy message")
            .focused($copyFocused)
    }

    @ViewBuilder private var truncation: some View {
        if entry.truncated {
            Text("Long message shortened. Open the original session for the full output.")
                .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(8)
        }
    }
}
