import AppKit
import RelayDesktopCore
import SwiftUI

extension View {
    /// Hosts the message composer over the whole window; `agentrelay://`
    /// message links open it.
    func messageComposer(_ relay: RelayModel, model: AppModel) -> some View {
        sheet(isPresented: Binding(get: { model.isComposingMessage }, set: { model.isComposingMessage = $0 })) {
            MessageSheet(relay: relay).environment(model)
        }
    }
}

/// A message to any relay address — a name, or the exact address one agent
/// on one machine has. It says whether the recipient runs before a send,
/// what the send met after it, and whether a reply is expected.
struct MessageSheet: View {
    var relay: RelayModel
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ComposerDraftFlow()

    private var endpoint: String { RelayModel.endpoint(model.messageEndpoint) }
    private var accountScope: RelayModel.SendAccountScope? { relay.sendAccountScope }
    private var draftText: Binding<String> {
        Binding(get: { draft.text }, set: { draft.edit($0, at: endpoint, relay: relay) })
    }

    private var canSend: Bool {
        !endpoint.isEmpty && draft.canSend
    }

    /// The history read last, with messages sent since shown as on their way.
    private var history: History? { relay.shownHistory(at: endpoint) }

    private var recipient: Recipient? { relay.recipient(at: endpoint) }

    /// Sending to a recipient that is not running queues the message; the
    /// button says so.
    private var queues: Bool { MessageDelivery.queues(recipient) }

    /// What the To field searches while no one is picked.
    @State private var search = ""
    @State private var highlighted = 0
    @FocusState private var focus: Field?
    private enum Field { case search, message }

    private var options: [MessagePickOption] { MessagePick.options(relay.roster, query: search) }
    private var picked: MessagePickOption? { MessagePick.option(endpoint, roster: relay.roster) }
    private var agentName: String { picked?.name ?? MessagePick.name(endpoint) }

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(MessagePickCopy.title).zoomFont(size: 14, weight: .medium)
                Spacer(minLength: 0)
                Button { dismiss() } label: { Image(systemName: "xmark").zoomFrame(width: 24, height: 24) }
                    .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
                    .accessibilityLabel(MessagePickCopy.close).keyboardShortcut(.cancelAction)
            }
            .zoomPadding(.leading, 20).zoomPadding(.trailing, 12).zoomPadding(.top, 14).zoomPadding(.bottom, 10)
            Divider().hidden().overlay(CloudTheme.hairline)
            HStack(spacing: 10) {
                Text(MessagePickCopy.to).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                if endpoint.isEmpty {
                    TextField(MessagePickCopy.search, text: $search)
                        .textFieldStyle(.plain).zoomFont(size: 14).zoomFrame(height: 42)
                        .focused($focus, equals: .search)
                        .onSubmit { pickHighlighted() }
                        .onKeyPress(.downArrow) { highlighted = min(highlighted + 1, max(options.count - 1, 0)); return .handled }
                        .onKeyPress(.upArrow) { highlighted = max(highlighted - 1, 0); return .handled }
                } else {
                    recipientChip
                    Spacer(minLength: 0)
                }
            }
            .zoomPadding(.horizontal, 20).zoomFrame(minHeight: 44)
            Divider().hidden().overlay(CloudTheme.hairline)
            if endpoint.isEmpty {
                pickList
            } else {
                TextField(MessagePickCopy.placeholder(agentName), text: draftText, axis: .vertical)
                    .textFieldStyle(.plain).zoomFont(size: 14).lineLimit(6...12)
                    .focused($focus, equals: .message)
                    .zoomPadding(.horizontal, 20).zoomPadding(.vertical, 16)
                    .zoomFrame(minHeight: 140, alignment: .topLeading)
                statusLine.zoomPadding(.horizontal, 20).zoomPadding(.bottom, 6)
                HStack(spacing: 10) {
                    Text(footHint).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(MessagePickCopy.hint).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                    sendButton
                }
                .zoomPadding(.leading, 20).zoomPadding(.trailing, 12).zoomPadding(.top, 10).zoomPadding(.bottom, 12)
            }
        }
        .zoomFrame(width: 520)
        .onChange(of: search) { highlighted = 0 }
        .onChange(of: endpoint.isEmpty, initial: true) { _, empty in focus = empty ? .search : .message }
        .onChange(of: endpoint) { _, endpoint in
            relay.composerShows(endpoint)
            draft.recover(at: endpoint, relay: relay)
        }
        .onChange(of: accountScope) { _, _ in
            draft.accountChanged(at: endpoint, relay: relay)
        }
        .onChange(of: relay.interruptedDraftRevision) { _, _ in
            draft.recover(at: endpoint, relay: relay)
        }
        // A new message gives the last send's note way to the recipient's
        // state, so a warning about it is never hidden behind it.
        .onChange(of: draft.text) { if !$1.isEmpty { relay.forgetLastSend() } }
        .onAppear {
            relay.openComposer(endpoint)
            draft.appear(at: endpoint, relay: relay)
        }
        .onDisappear {
            draft.disappear(at: endpoint, relay: relay)
            relay.closeComposer()
        }
    }

    /// The picked agent, with its place when another has the same name.
    private var recipientChip: some View {
        HStack(spacing: 6) {
            AgentIconView(source: picked?.provider ?? "agent", size: 14)
            Text("@\(agentName)").zoomFont(size: 13, weight: .medium).lineLimit(1)
            if let picked, picked.shared {
                Text(picked.place).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(1)
            }
            Button { model.messageEndpoint = ""; search = "" } label: {
                Image(systemName: "xmark").zoomFont(size: 9, weight: .semibold).zoomFrame(width: 18, height: 18)
            }
            .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
            .accessibilityLabel(MessagePickCopy.remove(agentName))
        }
        .zoomPadding(.leading, 8).zoomPadding(.trailing, 4).zoomFrame(height: 26)
        .background(RoundedRectangle(cornerRadius: 6).fill(CloudTheme.muted))
    }

    /// Agents on the relay that match the search: pick one to write to it.
    /// A typed address that none matches is picked as it is.
    private var pickList: some View {
        let options = self.options
        return ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(search.isEmpty ? MessagePickCopy.onRelay : MessagePickCopy.found(options.count))
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                    .zoomPadding(.horizontal, 12).zoomPadding(.vertical, 6)
                if options.isEmpty, !search.isEmpty {
                    Text(MessagePickCopy.noMatch(search)).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                        .zoomPadding(.horizontal, 12).zoomPadding(.vertical, 8)
                }
                ForEach(Array(options.enumerated()), id: \.element.id) { index, option in
                    Button { pick(option.endpoint) } label: {
                        HStack(spacing: 12) {
                            AgentIconView(source: option.provider ?? "agent", size: 20)
                            VStack(alignment: .leading, spacing: 0) {
                                Text("@\(option.name)").zoomFont(size: 13, weight: .medium).lineLimit(1)
                                if !option.title.isEmpty {
                                    Text(option.title).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                                }
                            }
                            Spacer(minLength: 8)
                            Text(option.place).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder).lineLimit(1)
                        }
                        .zoomPadding(.horizontal, 12).zoomFrame(height: 48)
                        .background(RoundedRectangle(cornerRadius: 8).fill(index == highlighted ? CloudTheme.hover : .clear))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .onHover { if $0 { highlighted = index } }
                }
            }
            .zoomPadding(8)
        }
        .zoomFrame(maxHeight: 320)
    }

    private func pickHighlighted() {
        let options = self.options
        if options.indices.contains(highlighted) {
            pick(options[highlighted].endpoint)
        } else {
            let typed = search.trimmingCharacters(in: .whitespacesAndNewlines)
            if !typed.isEmpty, !typed.contains(where: \.isWhitespace) {
                pick(typed.contains("@") ? typed : "@" + typed)
            }
        }
    }

    private func pick(_ endpoint: String) {
        model.messageEndpoint = endpoint
        search = ""
    }

    /// Where the message lands, or that it waits for an offline agent.
    private var footHint: String {
        if let picked {
            if picked.offline { return MessagePickCopy.offline(picked.name) }
            if !picked.title.isEmpty { return MessagePickCopy.arrives(picked.title, place: picked.place) }
            return picked.place
        }
        return endpoint
    }

    /// Before a send: whether the recipient runs. After one: what it met,
    /// updated as the recipient comes and goes.
    @ViewBuilder private var statusLine: some View {
        if let error = draft.error {
            Text(error).zoomFont(size: 12).foregroundStyle(.red)
        } else if let error = relay.conversationError {
            Text(error).zoomFont(size: 12).foregroundStyle(.red)
        } else if let note = relay.deliveryNote(at: endpoint) {
            Text(note.text).zoomFont(size: 12).foregroundStyle(color(note.tone))
        } else if let recipient, let warning = MessageDelivery.warning(for: recipient) {
            Text(warning).zoomFont(.caption)
                .foregroundStyle(recipient.agent == nil ? Color.red : Color.orange)
        }
    }

    private func color(_ tone: DeliveryTone) -> Color {
        switch tone {
        case .delivered: return .green
        case .waiting: return .orange
        case .failed: return .red
        case .unknown: return .secondary
        }
    }

    private var sendButton: some View {
        let label = draft.sending ? "Sending…" : (queues ? MessagePickCopy.queue : MessagePickCopy.send)
        return Button(action: send) {
            Image(systemName: "arrow.up").zoomFont(size: 16, weight: .semibold)
                .zoomFrame(width: 32, height: 32)
                .foregroundStyle(canSend ? .white : CloudTheme.placeholder)
                .background(RoundedRectangle(cornerRadius: 8).fill(canSend ? CloudTheme.settingsAction : CloudTheme.muted))
        }
        .buttonStyle(.plain)
        .keyboardShortcut(.return, modifiers: .command)
        .disabled(!canSend)
        .help(label).accessibilityLabel(label)
    }

    /// The box clears at once and the message shows as on its way; a failed
    /// send puts the text back unless something else was typed meanwhile.
    private func send() {
        let target = model.messageEndpoint
        guard let attempt = draft.begin(to: target, relay: relay) else { return }
        Task {
            let result = await relay.sendMessage(to: target, text: attempt.body,
                                                 expectedAccount: attempt.account,
                                                 draftScope: attempt.scope,
                                                 draftEndpoint: attempt.endpoint)
            draft.complete(result, attempt: attempt, at: endpoint, relay: relay)
            if result == .sent, RelayModel.endpoint(model.messageEndpoint) == attempt.endpoint {
                model.toast = MessagePickCopy.sent(MessagePick.name(attempt.endpoint))
                dismiss()
            }
        }
    }

}

struct DirectMessageBubble: View {
    let message: DirectMessage
    var markdown = false

    var body: some View {
        HStack {
            if message.mine { Spacer(minLength: 60) }
            VStack(alignment: message.mine ? .trailing : .leading, spacing: 3) {
                Text((message.threadId == nil ? "" : "↳ Reply · ") + (message.mine ? "You" : "@\(message.sender)"))
                    .zoomFont(.caption2).foregroundStyle(CloudTheme.secondary)
                Group {
                    if markdown { ChatMarkdownView(message.text, conversation: true) }
                    else { Text(message.text) }
                }
                    .textSelection(.enabled)
                    .zoomPadding(.horizontal, 10).zoomPadding(.vertical, 7)
                    .background(
                        message.mine ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.07),
                        in: RoundedRectangle(cornerRadius: 9)
                    )
                    .opacity(PendingMessages.isPending(message) ? 0.7 : 1)
                if PendingMessages.isPending(message) {
                    Text(PendingMessages.sending).zoomFont(.caption2).foregroundStyle(CloudTheme.secondary)
                }
            }
            if !message.mine { Spacer(minLength: 60) }
        }
        .zoomPadding(.leading, message.threadId == nil ? 0 : 28)
    }
}
