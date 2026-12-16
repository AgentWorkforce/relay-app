import SwiftUI

/// The reply chip under a DM root: its reply count, last reply time and an
/// unread dot.
struct DMThreadChip: View {
    let summary: DMThreadSummary
    let unread: Bool
    let accent: Color
    let action: () -> Void

    static func label(_ summary: DMThreadSummary, unread: Bool, now: Date = Date()) -> String {
        let count = summary.replyCount == 1 ? "1 reply" : "\(summary.replyCount) replies"
        var parts = [count]
        if let last = summary.lastReplyAt {
            parts.append("last reply \(last.formatted(.relative(presentation: .named, unitsStyle: .abbreviated)))")
        }
        if unread { parts.append("unread") }
        return parts.joined(separator: ", ")
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                if unread {
                    Circle().fill(accent).frame(width: 7, height: 7)
                }
                Image(systemName: "bubble.left.and.bubble.right").font(.system(size: 10, weight: .semibold))
                Text(summary.replyCount == 1 ? "1 reply" : "\(summary.replyCount) replies")
                    .font(.system(size: 11, weight: .semibold))
                if let last = summary.lastReplyAt {
                    Text(last, format: .relative(presentation: .named, unitsStyle: .abbreviated))
                        .font(.system(size: 11)).foregroundStyle(.secondary)
                }
            }
            .foregroundStyle(accent)
            .padding(.horizontal, 9).padding(.vertical, 5)
            .background(accent.opacity(0.1), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Self.label(summary, unread: unread))
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier(unread ? "Thread chip unread" : "Thread chip")
    }
}

/// A DM thread: the root, its replies oldest first, and a composer that
/// answers the root or a picked reply while keeping the root.
struct DMThreadView: View {
    @ObservedObject var client: RelayClient
    let peerName: String
    let accent: Color
    @State private var draft = ""
    @State private var sending = false
    @State private var notice: String?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Group {
                if let thread = client.openThread {
                    content(thread)
                } else {
                    Color.clear
                }
            }
            #if DEBUG
            .overlay(alignment: .topLeading) {
                if DMThreadsFixture.enabled { DMThreadsFixtureProbe() }
            }
            #endif
            .navigationTitle("Thread")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Done") { client.closeThread() }
                        .accessibilityIdentifier("Close thread")
                }
            }
        }
    }

    private func content(_ thread: DMOpenThread) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if let root = thread.root {
                        bubble(root, isRoot: true, thread: thread)
                    } else if thread.failed {
                        Text("This thread could not load. Pull down or reopen it to try again.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    } else {
                        ProgressView().frame(maxWidth: .infinity)
                    }
                    HStack(spacing: 8) {
                        Text(thread.replies.count == 1 ? "1 reply" : "\(thread.replies.count) replies")
                            .font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                            .accessibilityIdentifier("Thread reply count")
                        Rectangle().fill(Color.primary.opacity(0.08)).frame(height: 1)
                    }.padding(.vertical, 4)
                    if thread.loaded, thread.replies.isEmpty {
                        Text("No replies yet. Your reply goes to \(peerName) in this thread only.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    ForEach(thread.replies) { reply in
                        bubble(reply, isRoot: false, thread: thread)
                            .id(reply.id)
                    }
                    Color.clear.frame(height: 1).id("thread-end")
                }
                .padding(16)
            }
            .refreshable { await client.loadThread() }
            .scrollDismissesKeyboard(.interactively)
            .accessibilityIdentifier("Thread view")
            .onChange(of: thread.replies.last?.id) { _, _ in
                withAnimation { proxy.scrollTo("thread-end", anchor: .bottom) }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                composer(thread).background(Color(.systemBackground))
            }
        }
    }

    private func bubble(_ message: RelayMessage, isRoot: Bool, thread: DMOpenThread) -> some View {
        let parent = message.thread.replyToMessageID.flatMap { id in
            id == thread.rootID ? nil : thread.replies.first { $0.id == id }
        }
        return HStack(alignment: .bottom) {
            if message.mine { Spacer(minLength: 40) }
            VStack(alignment: .leading, spacing: 5) {
                if let parent {
                    // A reply to a reply: which one it answers.
                    Text("↳ \(senderName(parent)): \(parent.text)")
                        .font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                        .accessibilityLabel("In reply to \(senderName(parent))")
                }
                Text(message.text).font(.system(size: isRoot ? 15 : 14)).textSelection(.enabled)
                    .accessibilityIdentifier(isRoot ? "Thread root" : "Thread reply")
                HStack(spacing: 6) {
                    Text(senderName(message)).font(.system(size: 10)).foregroundStyle(.secondary)
                    if let date = message.createdAt {
                        Text(date, format: .dateTime.hour().minute()).font(.system(size: 10)).foregroundStyle(.secondary)
                    }
                    if !isRoot {
                        Spacer(minLength: 6)
                        Button { client.setThreadReplyTarget(message); focused = true } label: {
                            Label("Reply", systemImage: "arrowshape.turn.up.left").font(.system(size: 10, weight: .medium))
                        }
                        .buttonStyle(.plain).foregroundStyle(accent)
                        .accessibilityIdentifier("Reply to thread message")
                    }
                }
            }
            .padding(11)
            .background(message.mine ? accent.opacity(0.12) : Color(.secondarySystemGroupedBackground),
                        in: RoundedRectangle(cornerRadius: 12))
            .overlay {
                if isRoot { RoundedRectangle(cornerRadius: 12).stroke(accent.opacity(0.35), lineWidth: 1) }
            }
            if !message.mine { Spacer(minLength: 40) }
        }
    }

    private func senderName(_ message: RelayMessage) -> String {
        message.mine ? "You" : (message.sender.isEmpty ? peerName : message.sender)
    }

    private func composer(_ thread: DMOpenThread) -> some View {
        VStack(spacing: 0) {
            Divider()
            if let target = thread.replyTarget, target.id != thread.rootID {
                HStack(spacing: 6) {
                    Text("Replying to \(senderName(target)): \(target.text)")
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        .accessibilityIdentifier("Thread reply target")
                    Spacer()
                    Button { client.setThreadReplyTarget(nil) } label: { Image(systemName: "xmark.circle.fill") }
                        .buttonStyle(.plain).foregroundStyle(.secondary)
                        .accessibilityLabel("Reply to the thread instead")
                }.padding(.horizontal, 14).padding(.top, 8)
            }
            if let notice {
                Text(notice).font(.caption).foregroundStyle(.red)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 14).padding(.top, 6)
                    .accessibilityIdentifier("Thread reply notice")
            }
            HStack(spacing: 8) {
                TextField("Reply in thread", text: $draft, axis: .vertical)
                    .lineLimit(1...5)
                    .focused($focused)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityIdentifier("Thread reply field")
                Button { send() } label: {
                    if sending { ProgressView() } else { Image(systemName: "arrow.up.circle.fill").font(.title2) }
                }
                .disabled(sending || thread.root == nil
                          || draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityLabel("Send reply")
                .accessibilityIdentifier("Send thread reply")
            }
            .padding(12)
        }
    }

    private func send() {
        let text = draft
        sending = true
        notice = nil
        Task {
            let outcome = await client.sendThreadReply(text)
            sending = false
            switch outcome {
            case .sent:
                draft = ""
                await client.loadThread()
            case .rejected(.emptyText):
                break
            case .rejected(.parentOutsideThread):
                notice = "That message is not in this thread."
            case .failed(let message):
                notice = message
            }
        }
    }
}
