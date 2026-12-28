import SwiftUI

/// Finds who asked, and from which session, using only IDs the server recorded.
/// Names can be reused, so a matching name is never enough.
enum OwnerRequestOrigin {
    static func requester(of item: OwnerApprovalRequest, in agents: [RelayAgent]) -> RelayAgent? {
        let id = item.requester.agent_id
        guard !id.isEmpty else { return nil }
        return agents.first { isAgent($0) && ($0.registrationID == id || $0.id == id) }
    }
    static func session(of item: OwnerApprovalRequest, in agents: [RelayAgent]) -> RelayAgent? {
        guard let id = item.origin_session_id else { return nil }
        let matches = agents.filter { isAgent($0) && $0.sessionID == id }
        return requester(of: item, in: matches) ?? matches.first
    }
    /// Where a request's Open leads: the session it came from or, failing that, the agent that asked.
    static func target(of item: OwnerApprovalRequest, in agents: [RelayAgent]) -> RelayAgent? {
        session(of: item, in: agents) ?? requester(of: item, in: agents)
    }
    /// What Open says. Only a session matched by its ID is called the one that asked.
    static func openLabel(for item: OwnerApprovalRequest, agent name: String, in agents: [RelayAgent]) -> String {
        session(of: item, in: agents) == nil ? "Open " + name + "'s current session" : "Open session"
    }
    private static func isAgent(_ agent: RelayAgent) -> Bool { !agent.isHuman && agent.source != .channel }

    /// An agent's prose with its line breaks kept; every other hidden character stays visible.
    static func lines(_ text: String) -> String {
        OwnerApprovalText.prose(text)
    }

    /// What the agent receives. An agent must not read "yes" in a chat as the owner's decision.
    static func message(_ text: String, about item: OwnerApprovalRequest) -> String {
        let title = lines(item.question ?? item.title).split(whereSeparator: \.isNewline).joined(separator: " / ")
        let short = title.count > 140 ? title.prefix(140) + "…" : title
        return "About your request \"\(short)\" (\(item.id)). This is a comment, not a decision; the request is unchanged.\n\n\(text)"
    }
}

/// Names one send. The key stays while the text does, so trying again after an unclear
/// failure is the same message to the server and can't arrive twice.
struct OwnerReplyAttempt {
    private var last: (text: String, key: String)?
    mutating func key(for text: String) -> String {
        if let last, last.text == text { return last.key }
        let key = UUID().uuidString
        last = (text, key)
        return key
    }
    mutating func delivered() { last = nil }
}

/// How the Inbox reaches the asking agent. The Inbox itself holds no messaging credentials.
struct OwnerWhyRoutes {
    var agents: [RelayAgent] = []
    var name: (RelayAgent) -> String = { $0.name }
    var open: (RelayAgent) -> Void = { _ in }
    /// Sends one message. The same key again means the same message.
    var reply: (_ text: String, _ agent: RelayAgent, _ key: String) async -> Bool = { _, _, _ in false }
}

/// Why an agent is asking: its own words, its session, and a way to ask back.
/// Nothing here decides a request.
struct OwnerWhySection: View {
    let item: OwnerApprovalRequest
    let routes: OwnerWhyRoutes
    let open: (RelayAgent) -> Void
    /// What opening the session costs on this page, when it costs anything.
    var warning: String?
    @State private var text = ""
    @State private var sending = false
    @State private var sent: String?
    @State private var failed = false
    @State private var attempt = OwnerReplyAttempt()
    @FocusState private var typing: Bool

    private var name: String { OwnerApprovalText.visible(item.requester.name) }
    private func shown(_ agent: RelayAgent) -> String { OwnerApprovalText.visible(routes.name(agent)) }
    /// The session the server recorded for this request.
    private var session: RelayAgent? { OwnerRequestOrigin.session(of: item, in: routes.agents) }
    /// Where Open and Reply both lead: that session or, failing that, the agent that asked.
    private var target: RelayAgent? { OwnerRequestOrigin.target(of: item, in: routes.agents) }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            reason
            origin
            reply
        }.frame(maxWidth: .infinity, alignment: .leading)
            .interactiveDismissDisabled(sending || !typed.isEmpty)
    }

    private var reason: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Why").font(.headline)
            if let note = item.note?.trimmingCharacters(in: .whitespacesAndNewlines), !note.isEmpty {
                Text(verbatim: OwnerRequestOrigin.lines(note)).textSelection(.enabled).accessibilityIdentifier("Why reason")
            } else {
                Text("No reason given").foregroundStyle(.secondary).accessibilityIdentifier("Why reason")
            }
            Text(verbatim: context).font(.subheadline).foregroundStyle(.secondary).accessibilityIdentifier("Why context")
        }
    }
    private var context: String {
        var parts = ["Asked by " + name]
        if let title = session?.sessionTitle, !title.isEmpty { parts.append("in \"" + OwnerApprovalText.visible(title) + "\"") }
        else if let id = item.origin_session_id { parts.append("in session " + OwnerApprovalText.visible(id.count > 12 ? id.prefix(8) + "…" : id)) }
        return parts.joined(separator: " ") + (item.severity == "blocking" ? ". Marked as blocking its work." : ".")
    }

    @ViewBuilder private var origin: some View {
        if let agent = target {
            VStack(alignment: .leading, spacing: 6) {
                Button { open(agent) } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "bubble.left.and.text.bubble.right")
                        Text(verbatim: OwnerRequestOrigin.openLabel(for: item, agent: shown(agent), in: routes.agents))
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                    }.font(.callout.weight(.medium)).padding(.horizontal, 16)
                        .frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle())
                }.buttonStyle(.plain).disabled(sending)
                    .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .accessibilityIdentifier("Why open session")
                let notes = [session != nil ? nil : item.origin_session_id == nil
                                ? "This request doesn't say which session it came from."
                                : "The session it came from isn't available here.", warning].compactMap { $0 }
                if !notes.isEmpty { Text(verbatim: notes.joined(separator: " ")).font(.caption).foregroundStyle(.secondary) }
            }
        } else {
            Text(verbatim: name + " isn't in your agent list, so you can't open its session or reply from here.")
                .font(.subheadline).foregroundStyle(.secondary).accessibilityIdentifier("Why no session")
        }
    }

    @ViewBuilder private var reply: some View {
        if let agent = target {
            VStack(alignment: .leading, spacing: 10) {
                Text(verbatim: "Reply to " + shown(agent)).font(.headline)
                // Send sits in the field, so the keyboard can't cover it.
                HStack(alignment: .bottom, spacing: 4) {
                    TextField("Ask a question or add context", text: $text, axis: .vertical).lineLimit(2...8)
                        .padding(.vertical, 14).focused($typing).disabled(sending).accessibilityIdentifier("Why reply")
                    Button { Task { await send(to: agent) } } label: {
                        Group {
                            if sending { ProgressView() } else { Image(systemName: "arrow.up.circle.fill").font(.system(size: 30)) }
                        }.frame(width: 44, height: 44).contentShape(Rectangle())
                    }.buttonStyle(.plain).disabled(sending || typed.isEmpty).opacity(typed.isEmpty ? 0.3 : 1).padding(.bottom, 4)
                        .accessibilityLabel(sending ? "Sending reply" : "Send reply").accessibilityIdentifier("Why send")
                }.padding(.leading, 14).padding(.trailing, 4)
                    .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                Text("This sends a chat message. It doesn't answer or approve the request.")
                    .font(.caption).foregroundStyle(.secondary)
                if failed {
                    Text("Couldn't confirm that this was sent. Your text is still here; try again.")
                        .font(.subheadline).foregroundStyle(AlphaTheme.red).accessibilityIdentifier("Why reply failed")
                } else if let sent, typed.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Label { Text(verbatim: "Sent to " + shown(agent)) } icon: { Image(systemName: "checkmark.circle.fill") }
                            .font(.subheadline.weight(.medium)).foregroundStyle(AlphaTheme.green)
                            .accessibilityIdentifier("Why reply sent")
                        Text(verbatim: sent).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }
    private var typed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    @MainActor private func send(to agent: RelayAgent) async {
        let body = typed
        guard !sending, !body.isEmpty else { return }
        let key = attempt.key(for: body)
        sending = true
        failed = false
        let accepted = await routes.reply(OwnerRequestOrigin.message(body, about: item), agent, key)
        sending = false
        // Either way the result is below the field, where the keyboard would hide it.
        typing = false
        guard accepted else { failed = true; return }
        attempt.delivered()
        sent = body
        text = ""
        AccessibilityNotification.Announcement("Reply sent").post()
    }
}

/// The sheet behind a card's Why button.
struct OwnerWhyView: View {
    @Environment(\.dismiss) private var dismiss
    let item: OwnerApprovalRequest
    let routes: OwnerWhyRoutes
    let open: (RelayAgent) -> Void
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    Text(verbatim: item.question.map(OwnerRequestOrigin.lines) ?? item.title)
                        .font(.title3.weight(.semibold)).fixedSize(horizontal: false, vertical: true)
                    OwnerWhySection(item: item, routes: routes, open: open)
                }.padding(20)
            }
            .background(RelaySurface.grouped)
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(Text(verbatim: "Why " + OwnerApprovalText.visible(item.requester.name) + " is asking"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button("Done") { dismiss() } } }
        }
    }
}
