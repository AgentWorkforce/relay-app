import SwiftUI

struct AlphaOrchestratorView: View {
    @ObservedObject var client: RelayClient
    @ObservedObject var conversation: OrchestratorConversation
    let openConversation: (RelayAgent) -> Void
    let ask: (String) -> Void
    let add: () -> Void
    let microphone: () -> Void
    @State private var draft = ""

    private var waiting: [RelayAgent] {
        client.relayAgents.filter { agent in
            let status = client.rowModel(for: agent).status
            return !agent.isHuman && status == .waiting
        }
    }

    var body: some View {
        GeometryReader { geometry in
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 14) {
                        Text("What should your agents do?")
                            .font(.system(size: 28, weight: .semibold)).padding(.bottom, 6)
                        if conversation.turns.isEmpty {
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
                                suggestion("Summarize today", symbol: "sun.max", prompt: "Summarize today's work across my agents.")
                                suggestion("Check other machines", symbol: "desktopcomputer", prompt: "Check my other machines and summarize what needs attention.")
                                suggestion("Find overlaps", symbol: "square.on.square", prompt: "Find overlapping work across my agents.")
                            }.padding(.top, 6)
                        } else {
                            ForEach(conversation.turns) { turn in
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(turn.role == "user" ? "You" : "Relay").font(.caption.weight(.semibold))
                                        .foregroundStyle(AlphaTheme.muted)
                                    Text(turn.content).textSelection(.enabled)
                                        .accessibilityIdentifier(turn.role == "assistant" ? "Orchestrator answer" : "Orchestrator request")
                                    ForEach(Array(turn.references.enumerated()), id: \.offset) { _, reference in
                                        Label(reference.title ?? reference.sessionId, systemImage: "doc.text")
                                            .font(.caption).foregroundStyle(AlphaTheme.muted)
                                    }
                                    ForEach(turn.actions) { action in
                                        DisclosureGroup("Proposed message") {
                                            Text(action.message).textSelection(.enabled)
                                        }.font(.subheadline)
                                    }
                                }.padding(16).frame(maxWidth: .infinity, alignment: .leading)
                                    .background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 16))
                            }
                        }
                        if conversation.sending {
                            ProgressView("Relay is thinking…").accessibilityIdentifier("Orchestrator loading")
                        }
                        if let notice = conversation.contextNotice {
                            Text(notice).font(.caption).foregroundStyle(AlphaTheme.muted)
                        }
                        if let error = conversation.error {
                            VStack(alignment: .leading, spacing: 8) {
                                Text(error).accessibilityIdentifier("Orchestrator error")
                                if let last = conversation.turns.last, last.role == "user" {
                                    Button("Try again") { ask(last.content) }
                                }
                            }.foregroundStyle(AlphaTheme.orange)
                        }
                        Color.clear.frame(height: 1).id("orchestratorBottom")
                    }
                    .frame(maxWidth: 680, alignment: .leading).padding(20)
                    .frame(maxWidth: .infinity, minHeight: geometry.size.height, alignment: .bottom)
                }
                .scrollDismissesKeyboard(.interactively)
                .background(AlphaTheme.background)
                .onChange(of: conversation.turns.count) { _, _ in
                    withAnimation { proxy.scrollTo("orchestratorBottom", anchor: .bottom) }
                }
                .onChange(of: conversation.sending) { _, _ in
                    withAnimation { proxy.scrollTo("orchestratorBottom", anchor: .bottom) }
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { composer }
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
    private func suggestion(_ title: String, symbol: String, prompt: String) -> some View {
        Button { ask(prompt) } label: {
            Label(title, systemImage: symbol).font(.system(size: 17)).foregroundStyle(AlphaTheme.muted)
                .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading).padding(.horizontal, 12)
                .contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(conversation.sending)
    }
    private var composer: some View {
        HStack(spacing: 8) {
            Button(action: add) { Image(systemName: "plus").frame(width: 44, height: 44).contentShape(Rectangle()) }
                .accessibilityLabel("Start an agent")
            TextField("Ask Relay", text: $draft, axis: .vertical).lineLimit(1...5)
                .submitLabel(.send).onSubmit(send).disabled(conversation.sending)
            if draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                Button(action: microphone) { Image(systemName: "mic").frame(width: 44, height: 44).contentShape(Rectangle()) }
                    .accessibilityLabel("Choose an agent for a voice call")
            } else {
                Button(action: send) { Image(systemName: "arrow.up.circle.fill").frame(width: 44, height: 44).contentShape(Rectangle()) }
                    .accessibilityLabel("Ask Relay").disabled(conversation.sending)
            }
        }
        .padding(6).background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 28))
        .frame(maxWidth: 720).padding(.horizontal, 16).padding(.bottom, 12).padding(.top, 8)
        .frame(maxWidth: .infinity).background(AlphaTheme.background)
    }
    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !conversation.sending, !text.isEmpty else { return }
        guard text.utf16.count <= 12_000 else { ask(text); return }
        ask(text)
        draft = ""
    }
}
