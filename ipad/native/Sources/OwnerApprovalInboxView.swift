import SwiftUI

/// Embedded by the staging shell; owns no navigation stack or account credentials.
struct OwnerApprovalInboxView: View {
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("relay.ownerInboxHintDismissed") private var hintDismissed = false
    @StateObject private var inbox: OwnerApprovalInbox
    @State private var reviewing = false
    private let agentArtwork: (String) -> String?

    init(service: any OwnerApprovalServing, agentArtwork: @escaping (String) -> String? = { _ in nil }) {
        _inbox = StateObject(wrappedValue: OwnerApprovalInbox(service: service))
        self.agentArtwork = agentArtwork
    }
    init(inbox: OwnerApprovalInbox, agentArtwork: @escaping (String) -> String? = { _ in nil }) {
        _inbox = StateObject(wrappedValue: inbox)
        self.agentArtwork = agentArtwork
    }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if !hintDismissed, inbox.supportsDecisions, inbox.items.contains(where: { $0.kind == "approval" }) {
                    HStack(spacing: 12) {
                        Text("Swipe right to approve, left to deny")
                            .font(.subheadline).foregroundStyle(.secondary)
                        Spacer(minLength: 0)
                        Button("Got it") { hintDismissed = true }
                            .font(.subheadline.weight(.semibold)).frame(minHeight: 44)
                    }
                    Text("Swipes queue a decision. Review the request before confirming.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if inbox.busy { ProgressView("Updating inbox…").frame(maxWidth: .infinity) }
                if let notice = inbox.notice {
                    Text(verbatim: notice).font(.subheadline).foregroundStyle(.secondary)
                        .accessibilityIdentifier("Owner approval notice")
                }
                if inbox.items.isEmpty && !inbox.busy {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(inbox.needsRefresh ? "Your inbox is unavailable" : "Nothing needs you right now")
                            .font(.headline)
                        Text(inbox.needsRefresh ? "Pull to refresh and try again." : "When an agent asks a question or wants approval, it shows up here.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(20)
                        .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 24))
                }
                ForEach(inbox.items.filter { $0.id != inbox.review?.card.request.id }) { item in
                    OwnerApprovalRow(item: item, inbox: inbox, artwork: agentArtwork(item.requester.agent_id))
                }
                if inbox.truncated {
                    Text("Showing the first 100 requests. Refresh after deciding to load more.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Text("Done").font(.subheadline.weight(.medium)).foregroundStyle(.secondary).padding(.top, 12)
                if inbox.done.isEmpty {
                    Text("Confirmed decisions from this visit appear here.").font(.caption).foregroundStyle(.secondary)
                }
                ForEach(inbox.done) { item in
                    HStack(spacing: 12) {
                        OwnerApprovalAgentIcon(artwork: agentArtwork(item.requester.agent_id), size: 40)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(verbatim: item.title).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                            HStack(spacing: 4) {
                                Text(item.status.capitalized)
                                    .foregroundStyle(item.status == "denied" ? Color.red : item.status == "approved" ? .green : .secondary)
                                Text("· " + doneTime(item.settledAt))
                            }.font(.caption)
                        }
                    }.padding(.vertical, 6).accessibilityElement(children: .combine)
                }
                if let updated = inbox.updatedAt {
                    Text("Updated \(clockTime(updated))")
                        .font(.caption).foregroundStyle(.tertiary).frame(maxWidth: .infinity).padding(.top, 12)
                        .accessibilityIdentifier("Inbox updated time")
                }
                #if DEBUG
                if OwnerApprovalFixture.enabled {
                    Text(OwnerApprovalFixture.shared.report).font(.caption2)
                        .accessibilityIdentifier("Owner approval fixture report")
                }
                #endif
            }.padding(16).padding(.bottom, 16)
        }
        .background(RelaySurface.grouped)
        .navigationTitle("Inbox")
        .scrollDismissesKeyboard(.interactively)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { Task { await inbox.load() } } label: { Image(systemName: "arrow.clockwise") }
                    .disabled(inbox.busy || inbox.review != nil).accessibilityLabel("Refresh approvals")
            }
        }
        .safeAreaInset(edge: .bottom) {
            if let review = inbox.review {
                HStack(spacing: 12) {
                    Image(systemName: review.card.decision == .deny ? "xmark.circle.fill" : "checkmark.circle.fill")
                        .foregroundStyle(review.card.decision == .deny ? Color.red : .green)
                    Text(review.card.decision == .answer ? "Answer queued" : review.card.decision == .approve ? "Approval queued" : "Denial queued")
                        .font(.subheadline.weight(.medium))
                    Spacer(minLength: 0)
                    Button("Undo") { inbox.discard() }.frame(minHeight: 44)
                    Button("Review") { reviewing = true }.fontWeight(.semibold).frame(minHeight: 44)
                }
                .padding(.horizontal, 16).padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 20))
                .padding(.horizontal, 16).padding(.bottom, 8)
                .accessibilityIdentifier("Queued decision toast")
            }
        }
        .refreshable { if inbox.review == nil { await inbox.load() } }
        .task { await inbox.load() }
        .sheet(isPresented: $reviewing, onDismiss: { if !inbox.busy { inbox.discard() } }) {
            if let review = inbox.review { OwnerApprovalReviewView(review: review, inbox: inbox) }
        }
        .onChange(of: inbox.review?.id) { _, id in if id == nil { reviewing = false } }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { reviewing = false; inbox.reset() }
            else { Task { await inbox.load() } }
        }
        .onDisappear { reviewing = false; inbox.discard() }
    }
    private func doneTime(_ date: Date?) -> String {
        guard let date else { return "Time unavailable" }
        if Calendar.current.isDateInYesterday(date) { return "Yesterday" }
        return Calendar.current.isDateInToday(date) ? clockTime(date) : date.formatted(date: .abbreviated, time: .shortened)
    }
    private func clockTime(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: date)
    }
}

private struct OwnerApprovalAgentIcon: View {
    let artwork: String?
    var size: CGFloat = 24
    var body: some View {
        Group {
            if let artwork { Image(artwork).resizable().scaledToFit() }
            else { Image(systemName: "terminal").resizable().scaledToFit().padding(size * 0.2) }
        }.frame(width: size, height: size)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: size * 0.25))
            .accessibilityHidden(true)
    }
}

private struct OwnerApprovalRow: View {
    let item: OwnerApprovalRequest
    @ObservedObject var inbox: OwnerApprovalInbox
    let artwork: String?
    @State private var answering = false
    @State private var showingDetails = false
    @State private var answer = ""
    @State private var offset: CGFloat = 0
    @State private var horizontalDrag = false
    @State private var suppressDetailsUntil = Date.distantPast
    private var blocked: Bool { inbox.busy || inbox.needsRefresh || !inbox.supportsDecisions || inbox.review != nil }
    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { timeline in
            GeometryReader { geometry in
                ZStack {
                    if offset != 0 {
                        LinearGradient(colors: [swipeColor.opacity(0.15), swipeColor],
                                       startPoint: offset > 0 ? .leading : .trailing,
                                       endPoint: offset > 0 ? .trailing : .leading)
                        HStack {
                            if offset > 0 { Spacer() }
                            Label(offset > 0 ? "Approve" : "Deny", systemImage: offset > 0 ? "checkmark" : "xmark")
                                .font(.headline).foregroundStyle(.white).padding(20)
                            if offset < 0 { Spacer() }
                        }
                    }
                    card(now: timeline.date)
                        .background(RelaySurface.secondary)
                        .offset(x: offset)
                        .opacity(1 - min(abs(offset) / max(geometry.size.width, 1), 0.6))
                        .simultaneousGesture(DragGesture(minimumDistance: 16)
                            .onChanged { value in
                                guard item.kind == "approval", !blocked else { return }
                                if !horizontalDrag {
                                    guard abs(value.translation.width) > abs(value.translation.height) * 1.5 else { return }
                                    horizontalDrag = true
                                }
                                // A simultaneous drag must not also release the
                                // detail button beneath the person's finger.
                                suppressDetailsUntil = .now.addingTimeInterval(0.6)
                                offset = value.translation.width
                            }
                            .onEnded { _ in
                                if horizontalDrag { suppressDetailsUntil = .now.addingTimeInterval(0.6) }
                                defer { horizontalDrag = false; withAnimation(.spring(response: 0.3)) { offset = 0 } }
                                guard horizontalDrag, abs(offset) > geometry.size.width * 0.4 else { return }
                                queue(offset > 0 ? .approve : .deny)
                            })
                }.clipShape(RoundedRectangle(cornerRadius: 24))
            }
            .frame(height: cardHeight)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("Owner request \(item.id)")
            .accessibilityActions {
                if item.kind == "approval", !blocked {
                    Button("Queue approval") { queue(.approve) }
                    Button("Queue denial") { queue(.deny) }
                }
            }
        }
        .sheet(isPresented: $answering) { answerSheet }
        .sheet(isPresented: $showingDetails) {
            OwnerApprovalDetailView(requestID: item.id, inbox: inbox) { request, decision in
                showingDetails = false
                Task { await inbox.queue(request, decision: decision) }
            }
        }
    }
    @State private var cardHeight: CGFloat = 260
    private var swipeColor: Color { offset > 0 ? .green : .red }
    private func card(now: Date) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            Button {
                guard Date.now >= suppressDetailsUntil else { return }
                showingDetails = true
            } label: {
                VStack(alignment: .leading, spacing: 16) {
                    HStack(spacing: 8) {
                        OwnerApprovalAgentIcon(artwork: artwork)
                        Text(verbatim: OwnerApprovalText.visible(item.requester.name))
                            .font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(urgency(now: now)).font(.caption.weight(.semibold))
                            .foregroundStyle(item.severity != "normal" || (item.expires_at?.timeIntervalSince(now) ?? 3600) < 3600 ? Color.red : .secondary)
                    }
                    Text(verbatim: item.title).font(.title3.weight(.semibold)).fixedSize(horizontal: false, vertical: true)
                    if let note = item.note, !note.isEmpty {
                        Text(verbatim: OwnerApprovalText.visible(note)).font(.subheadline).foregroundStyle(.secondary)
                            .lineLimit(3).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityHint("Shows the complete request and its conditions")
                .accessibilityIdentifier("Owner request details " + item.id)
            if item.kind == "approval" {
                HStack(spacing: 10) {
                    Button { queue(.deny) } label: { Label("Deny", systemImage: "chevron.left").frame(maxWidth: .infinity, minHeight: 46) }
                        .foregroundStyle(.red).background(Color.red.opacity(0.12), in: Capsule())
                        .disabled(blocked || !item.permits(.deny, answer: nil, now: now)).accessibilityLabel("Queue denial")
                    Button { queue(.approve) } label: {
                        HStack { Text("Approve"); Image(systemName: "chevron.right") }.frame(maxWidth: .infinity, minHeight: 46)
                    }
                    .foregroundStyle(RelaySurface.background).background(Color.primary, in: Capsule())
                    .disabled(blocked || !item.permits(.approve, answer: nil, now: now)).accessibilityLabel("Queue approval")
                }.buttonStyle(.plain)
            } else if item.kind == "question" {
                Button { answering = true } label: { Label("Answer", systemImage: "text.bubble").frame(maxWidth: .infinity, minHeight: 46) }
                    .buttonStyle(.plain).background(Color.primary.opacity(0.08), in: Capsule())
            }
        }.padding(20)
        .background(GeometryReader { proxy in
            Color.clear.onAppear { cardHeight = proxy.size.height }
                .onChange(of: proxy.size.height) { _, height in cardHeight = height }
        })
        .fixedSize(horizontal: false, vertical: true)
    }
    private func urgency(now: Date) -> String {
        let prefix = item.severity == "normal" ? "" : item.severity == "blocking" ? "Blocking · " : "Urgent · "
        guard let deadline = item.expires_at else { return prefix + "No deadline" }
        let minutes = Int(ceil(deadline.timeIntervalSince(now) / 60))
        return minutes <= 0 ? "Expired" : prefix + "\(minutes) min left"
    }
    private var answerSheet: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    Text(verbatim: item.title).font(.title2.weight(.semibold))
                    if !inbox.supportsDecisions {
                        Text("Answering is not available on this server yet.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    if let options = item.structuredChoices {
                        ForEach(options) { option in
                            Button {
                                answering = false
                                Task { await inbox.queue(item, decision: .answer, choiceID: option.id) }
                            } label: {
                                Text(verbatim: OwnerApprovalText.visible(option.label))
                                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                            }
                            .buttonStyle(.bordered).accessibilityIdentifier("Owner choice " + option.id)
                            .disabled(blocked || !item.permits(.answer, answer: nil, choiceID: option.id, now: .now))
                        }
                    } else if item.choices != nil && item.choices != .null {
                        Text("These answer options are unavailable. Refresh and try again.")
                    } else {
                        TextField("Your answer", text: $answer, axis: .vertical).lineLimit(3...8)
                            .textFieldStyle(.roundedBorder).accessibilityIdentifier("Owner question answer")
                        Button("Queue answer") { answering = false; queue(.answer) }
                            .buttonStyle(.borderedProminent)
                            .disabled(blocked || !item.permits(.answer, answer: answer.trimmingCharacters(in: .whitespacesAndNewlines), now: .now))
                    }
                }.padding(20)
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("Answer question").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { answering = false } } }
        }
    }
    private func queue(_ decision: OwnerApprovalDecision) {
        guard !blocked else { return }
        Task { await inbox.queue(item, decision: decision, answer: decision == .answer ? answer : nil) }
    }
}

/// Native counterpart of the prototype request sheet. Conditions remain fully
/// visible, and both actions still prepare a separate human confirmation card.
private struct OwnerApprovalDetailView: View {
    @Environment(\.dismiss) private var dismiss
    let requestID: String
    @ObservedObject var inbox: OwnerApprovalInbox
    let queue: (OwnerApprovalRequest, OwnerApprovalDecision) -> Void
    @State private var item: OwnerApprovalRequest?
    @State private var notice: String?
    @State private var loading = false
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    if loading { ProgressView("Loading request…") }
                    if let notice {
                        Text(verbatim: notice).foregroundStyle(.secondary)
                        Button("Try again") { Task { await load() } }.disabled(loading)
                    }
                    if let item {
                        OwnerApprovalCardContent(item: item)
                        if item.kind == "approval" {
                            TimelineView(.periodic(from: .now, by: 1)) { timeline in
                                HStack(spacing: 12) {
                                    decision("Deny", .deny, item: item, now: timeline.date)
                                    decision("Approve", .approve, item: item, now: timeline.date)
                                }
                            }
                            Text("Review and confirm before your decision is sent.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        if item.status != "pending" {
                            Text("This request is \(item.status).").font(.subheadline)
                        } else if !inbox.supportsDecisions {
                            Text("Owner confirmations are not available on this server yet.")
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                }.padding(20)
            }
            .background(RelaySurface.grouped)
            .navigationTitle("Request details").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button("Done") { dismiss() } } }
        }
        .task { await load() }
    }
    private func decision(_ label: String, _ decision: OwnerApprovalDecision, item: OwnerApprovalRequest, now: Date) -> some View {
        Button { queue(item, decision) } label: {
            HStack(spacing: 6) {
                if decision == .deny { Image(systemName: "chevron.left") }
                Text(label)
                if decision == .approve { Image(systemName: "chevron.right") }
            }.frame(maxWidth: .infinity, minHeight: 52)
        }
        .buttonStyle(.plain).font(.body.weight(.medium))
        .foregroundStyle(decision == .deny ? Color.red : RelaySurface.background)
        .background(decision == .deny ? Color.red.opacity(0.14) : Color.primary, in: Capsule())
        .disabled(loading || inbox.busy || inbox.needsRefresh || !inbox.supportsDecisions || inbox.review != nil ||
                  !item.permits(decision, answer: nil, now: now))
        .accessibilityIdentifier("Queue detail " + decision.rawValue)
    }
    @MainActor private func load() async {
        guard !loading else { return }
        loading = true
        item = nil
        notice = nil
        defer { loading = false }
        do { item = try await inbox.detail(requestID) }
        catch is CancellationError { }
        catch { notice = (error as? OwnerApprovalFailure)?.localizedDescription ?? OwnerApprovalFailure.unavailable.localizedDescription }
    }
}

private struct OwnerApprovalCardContent: View {
    let item: OwnerApprovalRequest
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline) {
                Text(item.kind == "approval" ? "Approval request" : "Question").font(.headline)
                Spacer()
                Text(verbatim: OwnerApprovalText.visible(item.severity.capitalized))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(item.severity == "blocking" ? Color.red : Color.secondary)
            }
            Text(verbatim: "From @" + OwnerApprovalText.visible(item.requester.name)).font(.subheadline)
            Text(verbatim: "Requester ID: " + OwnerApprovalText.visible(item.requester.agent_id))
                .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if let actions = item.actions {
                ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(verbatim: OwnerApprovalText.visible(action.class)).font(.subheadline.weight(.semibold))
                        Text(verbatim: OwnerApprovalText.visible(action.target))
                            .font(.system(.subheadline, design: .monospaced)).textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                        ForEach(Array((action.conditions ?? []).enumerated()), id: \.offset) { _, condition in
                            Text(verbatim: OwnerApprovalText.visible(condition.display))
                                .font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
            if let question = item.question {
                Text("Agent question").font(.caption).foregroundStyle(.secondary)
                Text(verbatim: OwnerApprovalText.visible(question)).textSelection(.enabled)
            }
            if let note = item.note, !note.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Agent note").font(.caption).foregroundStyle(.secondary)
                    Text(verbatim: OwnerApprovalText.visible(note)).font(.subheadline).textSelection(.enabled)
                }.padding(10).background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
            }
            if item.kind == "approval", item.single_use != true || item.replacement_required == true {
                Text("This request must be replaced before it can be approved. You can still deny it.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let deadline = item.expires_at {
                Text("Request expires \(deadline.formatted(date: .abbreviated, time: .standard)).")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                Text("No request deadline.").font(.caption).foregroundStyle(.secondary)
            }
            Text(verbatim: "Request: " + OwnerApprovalText.visible(item.id))
                .font(.system(.caption2, design: .monospaced)).textSelection(.enabled)
            Text(verbatim: "Digest: " + OwnerApprovalText.visible(item.action_digest))
                .font(.system(.caption2, design: .monospaced)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct OwnerApprovalReviewView: View {
    let review: OwnerApprovalInbox.Review
    @ObservedObject var inbox: OwnerApprovalInbox
    private var label: String {
        switch review.card.decision {
        case .approve: "Confirm approval"
        case .deny: "Confirm denial"
        case .answer: "Confirm answer"
        }
    }
    var body: some View {
        NavigationStack {
            TimelineView(.periodic(from: .now, by: 1)) { timeline in
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        Text("Nothing is decided until you confirm.").font(.subheadline).foregroundStyle(.secondary)
                        OwnerApprovalCardContent(item: review.card.request)
                        if let answer = review.answerLabel {
                            Text("Your answer").font(.headline)
                            Text(verbatim: OwnerApprovalText.visible(answer)).textSelection(.enabled)
                        }
                        Text("Confirmation expires \(review.card.expires_at.formatted(date: .omitted, time: .standard)).")
                            .font(.caption).foregroundStyle(.secondary)
                        if review.card.expires_at <= timeline.date {
                            Text("This confirmation expired. Cancel and queue a fresh card.")
                        }
                        Button(label) { Task { await inbox.confirm() } }
                            .buttonStyle(.borderedProminent).tint(review.card.decision == .deny ? .red : .accentColor)
                            .disabled(inbox.busy || !review.card.validates(for: review.card.request, decision: review.card.decision,
                                                                        answer: review.answer, choiceID: review.choiceID, now: timeline.date))
                            .accessibilityIdentifier("Confirm owner decision")
                    }.padding(20)
                }
            }
            .navigationTitle("Queued decision")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("Cancel") { inbox.discard() }.disabled(inbox.busy)
                }
            }
        }
        .interactiveDismissDisabled(inbox.busy)
    }
}
