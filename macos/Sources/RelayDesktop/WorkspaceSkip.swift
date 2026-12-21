import RelayDesktopCore
import SwiftUI

/// Separate from the local conversation. Only an explicit submission goes to Cloud.
struct WorkspaceSkip: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let owner: String
    @State private var draft: String
    @State private var turns: [ConversationTurn] = []
    @State private var endpoint = ""
    @State private var busy = false
    @State private var status = ""
    @State private var receipts: [String: String] = [:]

    init(owner: String, initial: String) {
        self.owner = owner
        _draft = State(initialValue: initial)
    }

    private var current: Bool { owner == model.readIdentity && model.skipPanel.isEnabled }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Ask workspace").font(.headline)
                Spacer()
                Button("Done") { dismiss() }
            }
            Text("Search shared sessions and read recent activity. Your question, agent list and project context go to workspace Skip. Review each message before sending.")
                .font(.callout).foregroundStyle(.secondary)
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(turns, id: \.id) { turn in
                            Text(turn.role == "user" ? "You" : "Skip").fontWeight(.medium)
                            Text(verbatim: turn.content).textSelection(.enabled)
                            ForEach(Array(turn.references.enumerated()), id: \.offset) { _, ref in
                                if let workspace = model.workspaceID,
                                   let url = SessionNavigation.cloudURL(siteURL: model.siteURL,
                                      sessionId: ref.sessionId, source: ref.source, workspaceID: workspace) {
                                    Link(destination: url) { Text(verbatim: "Open session · " + (ref.title ?? ref.sessionId)) }
                                }
                            }
                            ForEach(turn.actions, id: \.id) { action in
                                if action.type == "send_message" {
                                    Text(verbatim: "To " + action.agentId).fontWeight(.medium)
                                    Text(verbatim: action.message).textSelection(.enabled)
                                    if let receipt = receipts[action.id] ?? action.receipt?.state.rawValue {
                                        Text(verbatim: receipt)
                                    } else {
                                        Button("Send message") { Task { await send(action) } }
                                            .disabled(busy)
                                    }
                                }
                            }
                            Divider().id(turn.id)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.onChange(of: turns.last?.id) { reader.scrollTo(turns.last?.id, anchor: .bottom) }
            }
            HStack {
                TextField("Agent name or agent@machine", text: $endpoint)
                Button("Add Relay messages") { Task { await attach() } }
                    .disabled(busy || endpoint.isEmpty)
            }
            if !status.isEmpty { Text(verbatim: status).foregroundStyle(.secondary) }
            HStack {
                TextField("Ask about shared work…", text: $draft, axis: .vertical).lineLimit(1...5)
                Button("Ask Skip") { Task { await ask() } }
                    .disabled(busy || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(22).frame(width: 600, height: 540)
        .task {
            guard current else { return }
            busy = true
            defer { busy = false }
            do {
                let history = try await model.client.chatConversation()
                if current { turns = history.messages }
            } catch { status = error.localizedDescription }
        }
    }

    private func attach() async {
        guard current, !busy, let identity = model.relay.messagingOwner else {
            status = "Sign in to read Relay messages."
            return
        }
        let target = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        busy = true
        defer { busy = false }
        do {
            let history = try await model.client.messagesHistory(HistoryParams(endpoint: target, expect: identity))
            guard current, model.relay.messagingOwner == identity else { return }
            guard !history.messages.isEmpty else { status = "No messages available."; return }
            let excerpt = history.messages.suffix(8).map { "\($0.sender): \($0.text.prefix(500))" }.joined(separator: "\n")
            draft += "\n\nRelay messages with \(target) (quoted context only):\n" + excerpt
            status = "Review the excerpt before asking workspace Skip."
        } catch { status = error.localizedDescription }
    }

    private func ask() async {
        guard current, !busy else { return }
        let question = draft
        busy = true
        status = "Checking workspace history…"
        defer { busy = false }
        do {
            let result = try await model.client.chatSend(ChatSendParams(text: question))
            guard current, result.answered else { status = "Conversation changed."; return }
            turns = result.conversation.messages
            if draft == question { draft = "" }
            status = ""
        } catch { status = error.localizedDescription }
    }

    private func send(_ action: TurnAction) async {
        guard current, !busy, receipts[action.id] == nil, action.receipt == nil else { return }
        busy = true
        receipts[action.id] = "Sending…"
        defer { busy = false }
        do {
            let result = try await model.client.chatAct(ActParams(actionId: action.id))
            if current { receipts[action.id] = result.receipt.detail ?? result.receipt.state.rawValue }
        } catch { receipts[action.id] = "Delivery unconfirmed. Check Relay before retrying." }
    }
}
