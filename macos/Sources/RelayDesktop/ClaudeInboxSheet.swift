import RelayDesktopCore
import SwiftUI

/// The person chooses both ends; no title or message timing guesses a route.
struct ClaudeInboxSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var options: ClaudeInboxOptions?
    @State private var identity = ""
    @State private var session = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Claude Chat inboxes").font(.title2.bold())
            Text("Ask Claude to ‘Go on Agent Relay’, then choose its Relay inbox and the Claude chat that should receive its messages. Existing sharing and incoming-message settings apply.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let options {
                        if let message = options.message {
                            Text(message).font(.callout).foregroundStyle(.secondary)
                        }
                        if options.available {
                            Picker("Relay inbox", selection: $identity) {
                                Text("Choose an inbox").tag("")
                                ForEach(options.targets, id: \.identityId) { target in
                                    Text(target.agentName).tag(target.identityId)
                                }
                            }
                            Picker("Claude chat", selection: $session) {
                                Text("Choose a chat").tag("")
                                ForEach(options.sessions, id: \.sessionId) { chat in
                                    Text(chat.title).tag(chat.sessionId)
                                }
                            }
                            Button("Link inbox to chat") { Task { await link() } }
                                .disabled(identity.isEmpty || session.isEmpty || busy)
                        }
                        if !options.bindings.isEmpty {
                            Divider()
                            ForEach(options.bindings, id: \.id) { binding in
                                HStack {
                                    VStack(alignment: .leading) {
                                        Text(binding.agentName).fontWeight(.medium)
                                        Text(options.sessions.first { $0.sessionId == binding.sessionId }?.title ?? "Unavailable Claude chat (\(binding.sessionId.suffix(8)))")
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Unlink") { Task { await unlink(binding.id) } }
                                        .disabled(busy)
                                }
                            }
                        }
                    } else if busy { ProgressView("Loading inboxes…") }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(minHeight: 120, maxHeight: 360)
            if let error {
                Text(error).font(.callout).foregroundStyle(.red).textSelection(.enabled)
            }
            HStack {
                Button("Refresh") { Task { await refresh() } }.disabled(busy)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding(24).frame(width: 560)
        .task { await refresh() }
    }

    @MainActor private func refresh() async {
        busy = true
        options = nil
        switch await model.claudeInboxOptions() {
        case .success(let value): options = value; error = nil
        case .failure(let failure): error = failure.message
        }
        busy = false
    }

    @MainActor private func link() async {
        busy = true
        if let failure = await model.linkClaudeInbox(identity: identity, session: session) {
            error = failure
            busy = false
        } else {
            identity = ""; session = ""
            await refresh()
        }
    }

    @MainActor private func unlink(_ binding: String) async {
        busy = true
        if let failure = await model.unlinkClaudeInbox(binding) {
            error = failure
            busy = false
        } else { await refresh() }
    }
}
