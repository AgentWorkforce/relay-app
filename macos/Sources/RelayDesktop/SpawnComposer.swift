import SwiftUI
import RelayDesktopCore

/// The message box under a local agent's transcript or a direct Chat.
struct SpawnComposer: View {
    var relay: RelayModel
    let name: String
    let address: String?
    var localSessionID: String? = nil
    var chatNote: String? = nil
    var isChat = false
    /// Why the session refuses what you type (a GitHub Copilot chat): the
    /// box and Send are off and this note says why.
    var refusal: String? = nil
    @State private var draft = ComposerDraftFlow()
    @State private var localReceipt: MessageState?
    @FocusState private var focused: Bool
    private var accountScope: RelayModel.SendAccountScope? { relay.sendAccountScope }
    private var draftEndpoint: String { localSessionID.map { "local-session:\($0)" } ?? address ?? "unavailable" }
    private var draftText: Binding<String> {
        Binding(get: { draft.text }, set: { draft.edit($0, at: draftEndpoint, relay: relay) })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .bottom, spacing: 8) {
                TextField(SpawnHandover.composerPlaceholder(name), text: draftText, axis: .vertical)
                    .textFieldStyle(.plain).lineLimit(1...8)
                    .focused($focused)
                    .zoomPadding(.vertical, 5)
                    .accessibilityLabel(SpawnHandover.composerPlaceholder(name))
                    .onSubmit { if draft.canSubmitWithReturn, refusal == nil { send() } }
                    .disabled(refusal != nil)
                Button(sendLabel, action: send)
                    .buttonStyle(AgentRelayPrimaryButtonStyle())
                    .disabled(!draft.canSend || refusal != nil)
            }
            .zoomPadding(.leading, 14).zoomPadding(.trailing, 6).zoomPadding(.vertical, 6)
            .background(CloudTheme.card, in: AgentRelayButtonShape(radius: 20))
            .overlay(AgentRelayButtonShape(radius: 20).stroke(focused ? CloudTheme.ring : CloudTheme.border, lineWidth: focused ? 2 : 1))
            .contentShape(AgentRelayButtonShape(radius: 20))
            .onTapGesture { focused = true }
            status
        }
        .zoomFrame(maxWidth: 760, alignment: .leading)
        .zoomPadding(.horizontal, 32).zoomPadding(.vertical, 12)
        .frame(maxWidth: .infinity)
        .onAppear {
            if !isChat, let address { relay.openComposer(address, inTranscript: true) }
            draft.appear(at: draftEndpoint, relay: relay)
        }
        .onDisappear {
            draft.disappear(at: draftEndpoint, relay: relay)
            if !isChat { relay.closeComposer(inTranscript: true) }
        }
        .onChange(of: accountScope) { _, _ in
            draft.accountChanged(at: draftEndpoint, relay: relay)
        }
        .onChange(of: draftEndpoint) { _, endpoint in
            localReceipt = nil
            draft.recover(at: endpoint, relay: relay)
        }
        .onChange(of: relay.interruptedDraftRevision) { _, _ in
            draft.recover(at: draftEndpoint, relay: relay)
        }
        .onChange(of: draft.text) { _, text in
            guard !text.isEmpty else { return }
            if localSessionID == nil { relay.forgetLastSend() }
            else { localReceipt = nil }
        }
    }

    private var sendLabel: String {
        if draft.sending { return localSessionID != nil && address == nil ? "Joining…" : "Sending…" }
        if isChat, localSessionID == nil, let address, MessageDelivery.queues(relay.recipient(at: address)) {
            return "Queue Anyway"
        }
        return SpawnHandover.send
    }

    @ViewBuilder private var status: some View {
        if let error = draft.error {
            Text(error).zoomFont(.caption).foregroundStyle(.red)
        } else if let localReceipt {
            let note = MessageDelivery.note(localReceipt, recipient: nil, refusesOwnerInput: refusal != nil)
            Text(note.text).zoomFont(.caption)
                .foregroundStyle(refusal != nil && note.tone == .failed ? Color.red : CloudTheme.secondary)
        } else if let address, let note = relay.deliveryNote(at: address) {
            Text(note.text).zoomFont(.caption)
                .foregroundStyle(refusal != nil && note.tone == .failed ? Color.red : CloudTheme.secondary)
        } else if let refusal {
            Text(refusal).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
        } else if let address, isChat, localSessionID == nil,
                  let warning = relay.recipient(at: address).flatMap(MessageDelivery.warning) {
            Text(warning).zoomFont(.caption).foregroundStyle(CloudTheme.warning)
        } else {
            Text(chatNote ?? SpawnHandover.composerNote).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
        }
    }

    private func send() {
        guard refusal == nil, let attempt = draft.begin(to: draftEndpoint, relay: relay) else { return }
        localReceipt = nil
        Task {
            let result: RelayModel.SendMessageResult
            if let localSessionID {
                result = await relay.sendChatMessage(toLocalSession: localSessionID,
                                                     text: attempt.body, account: attempt.account,
                                                     draftScope: attempt.scope,
                                                     draftEndpoint: attempt.endpoint) { state in
                    if relay.sendAccountToken == attempt.account && draft.text.isEmpty {
                        localReceipt = state
                    }
                }
            } else if let address {
                result = await relay.sendMessage(to: address, text: attempt.body,
                                                 expectedAccount: attempt.account,
                                                 draftScope: attempt.scope,
                                                 draftEndpoint: attempt.endpoint)
            } else {
                result = .notSubmitted("This session has no relay address.")
            }
            draft.complete(result, attempt: attempt, at: draftEndpoint, relay: relay)
        }
    }
}
