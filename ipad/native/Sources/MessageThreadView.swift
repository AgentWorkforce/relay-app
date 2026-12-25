import SwiftUI

struct MessageThreadPresentation: Identifiable {
    let messageID: String
    let agent: RelayAgent
    let canReply: Bool
    let readContext: MessageThreadReadContext

    init(messageID: String, agent: RelayAgent, canReply: Bool,
         readContext: MessageThreadReadContext = .conversation) {
        self.messageID = messageID
        self.agent = agent
        self.canReply = canReply
        self.readContext = readContext
    }

    var id: String { agent.id + "|" + readContext.rawValue + "|" + messageID }
}

/// A focused conversation attached to one Relay message. Reads never mark
/// other participants' conversations read or send as the inspected agent.
struct MessageThreadView: View {
    @ObservedObject var client: RelayClient
    let presentation: MessageThreadPresentation
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL
    @State private var thread: RelayMessageThread?
    @State private var loading = false
    @State private var notice: String?
    @State private var draft = ""
    @State private var outgoing = OutgoingMessages()

    private var history: [OutgoingHistoryRow] {
        (thread?.replies ?? []).map {
            OutgoingHistoryRow(id: $0.id, text: $0.text, attachmentIDs: $0.attachments.map(\.id),
                               mine: $0.mine, createdAt: $0.createdAt, threadID: $0.thread.rootID)
        }
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 16) {
                        if let thread {
                            row(thread.parent)
                            Divider()
                            Text("\(thread.replies.count) \(thread.replies.count == 1 ? "reply" : "replies")")
                                .font(.caption).foregroundStyle(.secondary)
                            ForEach(thread.replies) { row($0) }
                            ForEach(outgoing.reconciled(agentID: presentation.agent.id, with: history).all) { pending in
                                VStack(alignment: .leading, spacing: 6) {
                                    Text(pending.text)
                                    switch pending.state {
                                    case .sending: Label("Sending…", systemImage: "clock").font(.caption)
                                    case .sent: Label("Sent", systemImage: "checkmark").font(.caption)
                                    case .failed:
                                        Text("Reply could not be confirmed.").font(.caption)
                                        Button("Retry reply") { retry(pending.id) }
                                    }
                                }.padding(12).background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 12))
                            }
                        } else if loading { ProgressView("Loading thread…") }
                        if let notice {
                            Text(notice).font(.footnote).foregroundStyle(.secondary)
                            Button("Refresh thread") { Task { await refresh() } }
                        }
                    }.padding()
                }
                .scrollDismissesKeyboard(.interactively)
                .refreshable { await refresh() }
                if presentation.canReply {
                    HStack(alignment: .bottom) {
                        TextField("Reply in thread", text: $draft, axis: .vertical)
                            .lineLimit(1...6).textFieldStyle(.roundedBorder)
                            .accessibilityIdentifier("Thread reply composer")
                        Button("Send", systemImage: "arrow.up.circle.fill") { send() }
                            .labelStyle(.iconOnly).font(.title2).frame(width: 44, height: 44)
                            .disabled(thread == nil || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .accessibilityIdentifier("Send thread reply")
                    }.padding()
                } else {
                    Text("This thread is from another conversation. Read only.")
                        .font(.footnote).foregroundStyle(.secondary).padding()
                }
            }
            .background(RelaySurface.background)
            .navigationTitle("Thread").navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Done") { dismiss() } }
        }
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            while !Task.isCancelled {
                await refresh()
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.messageArrived)) { _ in
            guard scenePhase == .active else { return }
            Task { await refresh() }
        }
        .onReceive(NotificationCenter.default.publisher(for: RelayPushState.channelMessageArrived)) { _ in
            guard scenePhase == .active else { return }
            Task { await refresh() }
        }
        .onChange(of: client.sessionGeneration) { _, _ in dismiss() }
        .onChange(of: client.selectedConversation) { _, _ in dismiss() }
        .onChange(of: client.cloudWorkspaceID) { _, _ in dismiss() }
    }

    private func row(_ message: RelayMessage) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(message.mine ? "You" : "@\(message.sender)").font(.caption.weight(.semibold))
                if let date = message.createdAt {
                    Text(date, format: .dateTime.month().day().hour().minute()).font(.caption).foregroundStyle(.secondary)
                }
            }
            Text(ChatLinks.render(message.text)).textSelection(.enabled)
            // The thread projection on older servers omits parent attachments;
            // preserve the authorized history copy when it is already loaded.
            ForEach(message.attachments.isEmpty ? client.messages.first(where: { $0.id == message.id })?.attachments ?? [] : message.attachments) { attachment in
                Button(attachment.filename, systemImage: "paperclip") {
                    Task {
                        do { openURL(try await client.downloadURL(for: attachment)) }
                        catch { notice = error.localizedDescription }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading).padding(12)
        .background(message.mine ? Color.accentColor.opacity(0.12) : RelaySurface.secondary,
                    in: RoundedRectangle(cornerRadius: 12))
        .accessibilityIdentifier("Thread message \(message.id)")
    }

    private func refresh() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let loaded = try await client.loadMessageThread(thread?.parent.id ?? presentation.messageID,
                                                            readContext: presentation.readContext)
            guard !Task.isCancelled else { return }
            thread = loaded
            notice = nil
            outgoing.reconcile(agentID: presentation.agent.id, with: history)
        } catch is CancellationError { }
        catch { notice = "This thread couldn’t refresh. Pull to try again." }
    }

    private func send() {
        guard presentation.canReply, let thread else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        draft = ""
        let pending = outgoing.begin(agentID: presentation.agent.id, text: text, attachments: [],
                                     history: history, threadID: thread.parent.id)
        post(pending)
    }

    private func retry(_ id: String) {
        Task {
            await refresh()
            if case .post(let pending) = outgoing.retry(id, history: history) { post(pending) }
        }
    }

    private func post(_ pending: OutgoingMessage) {
        let session = client.sessionGeneration, workspace = client.cloudWorkspaceID
        Task {
            let timers = OutgoingTimers()
            await timers.expireWhenUnanswered(pending.id, attempt: pending.attempt) { $0(&outgoing) }
        }
        Task {
            guard client.paired, client.sessionGeneration == session, client.cloudWorkspaceID == workspace else { return }
            let outcome = await client.send(pending.text, attachments: [], to: presentation.agent,
                                            idempotencyKey: pending.id, alerts: false, threadID: pending.threadID)
            outgoing.finish(pending.id, attempt: pending.attempt, outcome: outcome)
            await refresh()
            if case .accepted = outcome {
                await OutgoingTimers().settleWhenAccepted(pending.id) { $0(&outgoing) }
            }
        }
    }
}
