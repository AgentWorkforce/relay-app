import SwiftUI

struct AlphaOrchestratorView: View {
    @ObservedObject var client: RelayClient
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
                        suggestion("Summarize today", symbol: "sun.max", prompt: "Summarize today's work across my agents.")
                        suggestion("Check other machines", symbol: "desktopcomputer", prompt: "Check my other machines and summarize what needs attention.")
                        suggestion("Find overlaps", symbol: "square.on.square", prompt: "Find overlapping work across my agents.")
                    }.padding(.top, 6)
                }
                .frame(maxWidth: 680, alignment: .leading).padding(20)
                .frame(maxWidth: .infinity, minHeight: geometry.size.height, alignment: .bottom)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(AlphaTheme.background)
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
        }.buttonStyle(.plain)
    }
    private var composer: some View {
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
                    .accessibilityLabel("Continue with request")
            }
        }
        .padding(6).background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 28))
        .frame(maxWidth: 720).padding(.horizontal, 16).padding(.bottom, 12).padding(.top, 8)
        .frame(maxWidth: .infinity).background(AlphaTheme.background)
    }
    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        ask(text)
        draft = ""
    }
}
