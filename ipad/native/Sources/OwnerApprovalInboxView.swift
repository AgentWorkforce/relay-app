import SwiftUI

/// Embedded by the staging shell; owns no navigation stack or account credentials.
struct OwnerApprovalInboxView: View {
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    /// Set by the first decision. Until then the first swipeable card shows how.
    @AppStorage("relay.ownerInboxHintDismissed") private var swiped = false
    @StateObject private var inbox: OwnerApprovalInbox
    @State private var reviewing = false
    @State private var why: OwnerApprovalRequest?
    /// Opened once the sheet is gone; leaving the page under it would strand the sheet.
    @State private var opening: RelayAgent?
    private let routes: OwnerWhyRoutes
    private let agentArtwork: (String) -> String?

    init(service: any OwnerApprovalServing, routes: OwnerWhyRoutes = .init(), agentArtwork: @escaping (String) -> String? = { _ in nil }) {
        _inbox = StateObject(wrappedValue: OwnerApprovalInbox(service: service))
        self.routes = routes
        self.agentArtwork = agentArtwork
    }
    init(inbox: OwnerApprovalInbox, routes: OwnerWhyRoutes = .init(), agentArtwork: @escaping (String) -> String? = { _ in nil }) {
        _inbox = StateObject(wrappedValue: inbox)
        self.routes = routes
        self.agentArtwork = agentArtwork
    }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if inbox.busy, inbox.items.isEmpty { ProgressView("Updating inbox…").frame(maxWidth: .infinity) }
                if let notice = inbox.notice {
                    Text(verbatim: notice).font(.subheadline).foregroundStyle(.secondary)
                        .accessibilityIdentifier("Owner approval notice")
                }
                if inbox.waiting.isEmpty && !inbox.busy {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(inbox.needsRefresh ? "Your inbox is unavailable" : "Nothing needs you right now")
                            .font(.headline)
                        Text(inbox.needsRefresh ? "Pull to refresh and try again." : "When an agent asks a question or wants approval, it shows up here.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, alignment: .leading).padding(20)
                        .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 24))
                }
                ForEach(inbox.waiting) { item in
                    OwnerApprovalRow(item: item, inbox: inbox, artwork: agentArtwork(item.requester.agent_id),
                                     peek: !swiped && inbox.canDecide && item.id == firstSwipeable, routes: routes, why: { why = item }) { swiped = true }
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
                                    .foregroundStyle(item.status == "denied" ? AlphaTheme.red : item.status == "approved" ? AlphaTheme.green : .secondary)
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
            }.padding(16).padding(.bottom, 104)
        }
        #if DEBUG
        // Outside the lazy list, so tests can read it wherever the list is scrolled.
        .overlay(alignment: .topLeading) {
            if OwnerApprovalFixture.enabled {
                Text(OwnerApprovalFixture.shared.report).font(.caption2).foregroundStyle(.clear).allowsHitTesting(false)
                    .accessibilityIdentifier("Owner approval fixture report")
            }
        }
        #endif
        .background(RelaySurface.grouped)
        .navigationTitle("Inbox")
        .scrollDismissesKeyboard(.interactively)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { Task { await inbox.load() } } label: { Image(systemName: "arrow.clockwise") }
                    .disabled(inbox.busy || inbox.held != nil || inbox.review != nil).accessibilityLabel("Refresh approvals")
            }
        }
        .overlay(alignment: .bottom) {
            ZStack {
                if let held = inbox.held {
                    OwnerHeldToast(held: held, ready: inbox.review != nil, undo: { inbox.undo() }, review: { reviewing = true })
                        .id(held.id).transition(.opacity)
                }
            }.animation(.easeInOut(duration: 0.16), value: inbox.held?.id)
        }
        .refreshable { await inbox.load() }
        .task { await inbox.load() }
        .sheet(isPresented: $reviewing, onDismiss: {
            if inbox.held?.needsConfirmation == true { inbox.undo() }
            openPending()
        }) {
            if let review = inbox.review {
                OwnerApprovalReviewView(review: review, inbox: inbox, routes: routes) { opening = $0; reviewing = false }
            }
        }
        .sheet(item: $why, onDismiss: openPending) { item in
            OwnerWhyView(item: item, routes: routes) { opening = $0; why = nil }
        }
        .onChange(of: inbox.review?.id) { _, id in if id == nil { reviewing = false } }
        // A swiped gated card goes straight to its Review, so it is confirmed or comes back
        // visibly instead of waiting unsent in the toast.
        .task(id: inbox.awaitingReview?.id) {
            guard inbox.awaitingReview != nil else { return }
            // Let a details or answer sheet that just closed finish leaving first.
            try? await Task.sleep(for: .milliseconds(450))
            guard !Task.isCancelled, inbox.awaitingReview != nil else { return }
            reviewing = true
        }
        .onChange(of: scenePhase) { _, phase in
            // A passing alert leaves a typed reply alone; leaving the app closes it.
            if phase == .background { why = nil }
            if phase != .active { reviewing = false; inbox.reset() }
            else { Task { await inbox.load() } }
        }
        // Finding Undo takes longer by ear than by eye.
        .onChange(of: voiceOver, initial: true) { _, on in inbox.undoWindow = Self.undoWindow(voiceOver: on) }
        // A held decision still goes out after its window, as the toast said. One that
        // needs confirming can't be confirmed from another page, so it is dropped.
        .onDisappear { reviewing = false; if inbox.held?.needsConfirmation == true { inbox.undo() } }
    }
    private func openPending() {
        guard let agent = opening else { return }
        opening = nil
        routes.open(agent)
    }
    private var firstSwipeable: String? { inbox.waiting.first { OwnerSwipe($0) != nil }?.id }
    private static func undoWindow(voiceOver: Bool) -> Duration {
        #if DEBUG
        if let seconds = OwnerApprovalFixture.undoSeconds { return .seconds(seconds) }
        #endif
        return .seconds(voiceOver ? 20 : 5)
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

/// What each side of a card does: right approves or says yes, left denies or says no.
struct OwnerSwipe {
    struct Side {
        /// On the button and beside the swipe.
        let title: String
        let decision: OwnerApprovalDecision
        var answer: OwnerQuestionStyle.Answer?
        /// The option this side sends, when the agent gave one.
        var choice: OwnerApprovalRequest.Choice?
        func permitted(_ item: OwnerApprovalRequest, now: Date) -> Bool {
            item.permits(decision, answer: answer?.text, choiceIDs: answer?.choiceIDs, now: now)
        }
    }
    let left: Side
    let right: Side
    /// nil when the card is answered with a tap instead.
    init?(_ item: OwnerApprovalRequest) {
        if item.kind == "approval" {
            left = Side(title: "Deny", decision: .deny)
            right = Side(title: "Approve", decision: .approve)
        } else if case .yesNo(let yes, let no) = item.questionStyle {
            func choice(_ answer: OwnerQuestionStyle.Answer) -> OwnerApprovalRequest.Choice? {
                item.structuredChoices?.first { [$0.id] == answer.choiceIDs }
            }
            left = Side(title: "No", decision: .answer, answer: no, choice: choice(no))
            right = Side(title: "Yes", decision: .answer, answer: yes, choice: choice(yes))
        } else { return nil }
    }
    /// The options' own words and descriptions, when they say more than Yes and No.
    var meaning: [String] {
        [right, left].compactMap { side in
            guard let choice = side.choice,
                  choice.description != nil || choice.label.lowercased() != side.title.lowercased() else { return nil }
            return OwnerApprovalText.prose(OwnerApprovalText.choiceLine(choice))
        }
    }
    /// The side a sent answer took; nil for any other answer, such as the person's own words.
    func side(answer: String?, choiceIDs: [String]?) -> Side? {
        [right, left].first { $0.decision == .answer && $0.answer?.text == answer && $0.answer?.choiceIDs == choiceIDs }
    }
}

/// A sideways pan over one card. It is settled with the list's own scrolling before either
/// starts: up and down always scrolls, sideways only ever moves the card. SwiftUI's drag
/// leaves that choice to each iOS version.
private struct OwnerCardPan: UIViewRepresentable {
    let enabled: Bool
    let moved: (CGFloat) -> Void
    let ended: (_ lifted: Bool) -> Void

    func makeUIView(context: Context) -> Probe { Probe() }
    func updateUIView(_ view: Probe, context: Context) {
        view.enabled = enabled
        view.moved = moved
        view.ended = ended
    }
    static func dismantleUIView(_ view: Probe, coordinator: ()) { view.detach() }

    /// Marks the card's place; the recognizer itself lives on the list.
    final class Probe: UIView, UIGestureRecognizerDelegate {
        var enabled = false
        var moved: (CGFloat) -> Void = { _ in }
        var ended: (Bool) -> Void = { _ in }
        private weak var list: UIScrollView?
        private lazy var pan: UIPanGestureRecognizer = {
            let pan = UIPanGestureRecognizer(target: self, action: #selector(panned))
            pan.maximumNumberOfTouches = 1
            pan.delegate = self
            return pan
        }()
        override init(frame: CGRect) {
            super.init(frame: frame)
            isUserInteractionEnabled = false
        }
        required init?(coder: NSCoder) { nil }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            detach()
            guard window != nil else { return }
            var parent = superview
            while let view = parent, !(view is UIScrollView) { parent = view.superview }
            list = parent as? UIScrollView
            list?.addGestureRecognizer(pan)
        }
        func detach() { pan.view?.removeGestureRecognizer(pan) }

        override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard recognizer === pan else { return super.gestureRecognizerShouldBegin(recognizer) }
            let velocity = pan.velocity(in: list), moved = pan.translation(in: list), now = pan.location(in: self)
            return enabled && abs(velocity.x) > abs(velocity.y) && bounds.contains(CGPoint(x: now.x - moved.x, y: now.y - moved.y))
        }
        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            other === list?.panGestureRecognizer
        }
        @objc private func panned() {
            switch pan.state {
            case .began, .changed: moved(pan.translation(in: list).x)
            case .ended: moved(pan.translation(in: list).x); ended(true)
            case .cancelled, .failed: ended(false)
            default: break
            }
        }
    }
}

/// One waiting request. Motion, sizes and colors follow the prototype's
/// src/app/inbox.tsx (relay-mobile-prototype 5513fb8a).
private struct OwnerApprovalRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let item: OwnerApprovalRequest
    @ObservedObject var inbox: OwnerApprovalInbox
    let artwork: String?
    /// Slide a little each way once, to show there is something on both sides.
    let peek: Bool
    let routes: OwnerWhyRoutes
    let why: () -> Void
    let decided: () -> Void
    @State private var answering = false
    @State private var showingDetails = false
    @State private var opening: RelayAgent?
    @State private var x: CGFloat = 0
    @State private var start: CGFloat = 0
    @State private var armed = 0
    @State private var dragging = false
    @State private var sliding = false
    @State private var width: CGFloat = 360
    @State private var suppressTapsUntil = Date.distantPast

    /// A swipe past this share of the card decides; anything shorter springs back.
    private static let commitShare: CGFloat = 0.4
    private static let labelWidth: CGFloat = 96
    private static let spring = Animation.interpolatingSpring(mass: 4, stiffness: 260, damping: 22)
    private static let easeInOutQuad = Animation.timingCurve(0.455, 0.03, 0.515, 0.955, duration: 0.38)

    private var swipe: OwnerSwipe? { OwnerSwipe(item) }
    private var blocked: Bool { !inbox.canDecide }
    private var commitAt: CGFloat { width * Self.commitShare }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 30)) { timeline in
            card(now: timeline.date)
                // The card's text steps back as it moves, so the side coming in reads clearly.
                .opacity(1 - 0.7 * min(abs(x) / max(commitAt, 1), 1))
                .background(RelaySurface.secondary)
                .offset(x: x)
                .background(RelaySurface.secondary)
                .overlay { if let swipe { glow(swipe) } }
                .background(OwnerCardPan(enabled: swipe != nil && !blocked && !sliding, moved: move, ended: settle))
                .background(GeometryReader { proxy in
                    Color.clear.onChange(of: proxy.size.width, initial: true) { _, value in width = value }
                })
                .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
                .contentShape(Rectangle())
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("Owner request \(item.id)")
        }
        .task(id: peek) { await showPeek() }
        .sheet(isPresented: $answering) { answerSheet }
        .sheet(isPresented: $showingDetails, onDismiss: { if let agent = opening { opening = nil; routes.open(agent) } }) {
            OwnerApprovalDetailView(requestID: item.id, inbox: inbox, routes: routes,
                                    open: { opening = $0; showingDetails = false }) { request, decision, answer in
                showingDetails = false
                decided()
                feedback(decision, answer: answer)
                Task { await inbox.decide(request, decision: decision, answer: answer?.text, choiceIDs: answer?.choiceIDs) }
            }
        }
    }

    // MARK: Swipe

    private func move(_ distance: CGFloat) {
        guard let swipe else { return }
        if !dragging { dragging = true; start = x }
        suppressTapsUntil = .now.addingTimeInterval(0.6)
        let moved = start + distance
        // A side that can't be taken gives a little and goes no further.
        x = (moved > 0 ? swipe.right : swipe.left).permitted(item, now: .now) ? moved : moved * 0.15
        let side = x > commitAt ? 1 : x < -commitAt ? -1 : 0
        if side != armed {
            armed = side
            if side != 0 { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
        }
    }
    /// The finger lifted or, when not `lifted`, the system took the touch away: that never decides.
    private func settle(lifted: Bool) {
        defer { dragging = false; armed = 0 }
        guard dragging else { return }
        suppressTapsUntil = .now.addingTimeInterval(0.6)
        guard lifted, armed != 0, let swipe else { return withAnimation(Self.spring) { x = 0 } }
        choose(armed > 0 ? swipe.right : swipe.left, toward: armed > 0 ? 1 : -1)
    }
    /// The card slides off to its side, then the decision goes into the Undo window.
    private func choose(_ side: OwnerSwipe.Side, toward direction: CGFloat) {
        guard !blocked, !sliding, side.permitted(item, now: .now) else { return withAnimation(Self.spring) { x = 0 } }
        sliding = true
        feedback(side.decision, answer: side.answer)
        withAnimation(.timingCurve(0.455, 0.03, 0.515, 0.955, duration: 0.2)) { x = direction * (width + 32) }
        Task {
            try? await Task.sleep(for: .milliseconds(200))
            decided()
            await inbox.decide(item, decision: side.decision, answer: side.answer?.text, choiceIDs: side.answer?.choiceIDs)
            // Undone, refused or failed: the card is back in its place.
            sliding = false
            x = 0
        }
    }
    private func feedback(_ decision: OwnerApprovalDecision, answer: OwnerQuestionStyle.Answer?) {
        var negative = decision == .deny
        if let swipe, let answer, swipe.left.answer == answer { negative = true }
        if negative { UIImpactFeedbackGenerator(style: .medium).impactOccurred() }
        else { UINotificationFeedbackGenerator().notificationOccurred(.success) }
    }
    private func showPeek() async {
        guard peek, !reduceMotion else { return }
        let far = Self.labelWidth * 0.8
        do {
            try await Task.sleep(for: .milliseconds(700))
            for (target, pause) in [(far, 380), (0, 530), (-far, 380), (0, 0)] as [(CGFloat, Int)] {
                guard !dragging, !sliding else { return }
                withAnimation(Self.easeInOutQuad) { x = target }
                try await Task.sleep(for: .milliseconds(pause))
            }
        } catch {
            if !dragging, !sliding { withAnimation(Self.spring) { x = 0 } }
        }
    }

    /// The color fades in from the side of the button it stands for, pinned in place while
    /// the card slides into it: green on the right, red on the left.
    private func glow(_ swipe: OwnerSwipe) -> some View {
        ZStack {
            side(swipe.right.title, symbol: "checkmark", color: AlphaTheme.green, edge: .trailing, progress: x / max(commitAt, 1))
            side(swipe.left.title, symbol: "xmark", color: AlphaTheme.red, edge: .leading, progress: -x / max(commitAt, 1))
        }.allowsHitTesting(false).accessibilityHidden(true)
    }
    private func side(_ title: String, symbol: String, color: Color, edge: HorizontalEdge, progress: CGFloat) -> some View {
        let trailing = edge == .trailing
        return LinearGradient(stops: [.init(color: color, location: 0), .init(color: color.opacity(0.6), location: 0.35),
                                      .init(color: color.opacity(0), location: 1)],
                              startPoint: trailing ? .trailing : .leading, endPoint: trailing ? .leading : .trailing)
            .overlay(alignment: trailing ? .trailing : .leading) {
                VStack(spacing: 4) {
                    Image(systemName: symbol).font(.system(size: 20))
                    Text(title).font(.system(size: 13, weight: .semibold))
                }.foregroundStyle(.white).frame(width: Self.labelWidth)
                    // The label reaches full white a little before the color does.
                    .opacity(min(max(progress / 0.6, 0), 1))
            }
            .frame(width: width * 0.55)
            .frame(maxWidth: .infinity, alignment: trailing ? .trailing : .leading)
            .opacity(min(max(progress, 0), 1))
    }

    // MARK: Card

    private func card(now: Date) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            tap {
                // A card that's slid open closes on tap; otherwise the tap opens every detail.
                if abs(x) > 4 { withAnimation(Self.spring) { x = 0 } } else { showingDetails = true }
            } label: {
                VStack(alignment: .leading, spacing: 16) {
                    HStack(spacing: 8) {
                        OwnerApprovalAgentIcon(artwork: artwork)
                        Text(verbatim: OwnerApprovalText.visible(item.requester.name))
                            .font(.system(size: 15)).foregroundStyle(.secondary).lineLimit(1)
                        Spacer(minLength: 4)
                        if item.severity != "normal" {
                            Text(item.severity == "blocking" ? "Blocking" : "Urgent").font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(AlphaTheme.orange).padding(.horizontal, 8).padding(.vertical, 2)
                                .background(AlphaTheme.orange.opacity(0.16), in: RoundedRectangle(cornerRadius: 6))
                        }
                        Text(timing(now: now)).font(.system(size: 13, weight: .medium).monospacedDigit())
                            .foregroundStyle(.secondary).lineLimit(1)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        OwnerApprovalPromptView(text: item.title, requestID: item.id)
                        if let source = OwnerApprovalText.sourceLine(item.source) {
                            Text(verbatim: source).font(.footnote).foregroundStyle(.secondary).lineLimit(2)
                                .accessibilityIdentifier("Owner request source " + item.id)
                        }
                        if let swipe, !swipe.meaning.isEmpty {
                            Text(verbatim: swipe.meaning.joined(separator: "\n")).font(.callout).foregroundStyle(.secondary)
                        }
                        if let note = item.note, !note.isEmpty {
                            Text(verbatim: OwnerApprovalText.prose(note)).font(.body).lineSpacing(4).foregroundStyle(.secondary)
                        }
                    }.multilineTextAlignment(.leading)
                }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }.accessibilityHint("Shows the complete request and its conditions")
                .accessibilityIdentifier("Owner request details " + item.id)
                .accessibilityActions {
                    if let swipe, !blocked {
                        if swipe.right.permitted(item, now: now) { Button(swipe.right.title) { choose(swipe.right, toward: 1) } }
                        if swipe.left.permitted(item, now: now) { Button(swipe.left.title) { choose(swipe.left, toward: -1) } }
                    }
                }
            Spacer(minLength: 0)
            tap(why) {
                HStack(spacing: 5) { Image(systemName: "questionmark.circle"); Text("Why?") }
                    .font(.system(size: 15, weight: .medium)).foregroundStyle(.secondary)
                    .frame(minHeight: 44).padding(.trailing, 16).contentShape(Rectangle())
            }.padding(.vertical, -10)
                .accessibilityLabel("Why is " + OwnerApprovalText.visible(item.requester.name) + " asking?")
                .accessibilityIdentifier("Owner request why " + item.id)
            if let swipe {
                // Each with an arrow pointing the way you'd swipe for it.
                HStack(spacing: 10) {
                    pill(swipe.left, toward: -1, now: now) {
                        Image(systemName: "chevron.left").font(.system(size: 14, weight: .semibold))
                        Text(swipe.left.title)
                    }.foregroundStyle(AlphaTheme.red).background(AlphaTheme.red.opacity(0.14), in: Capsule())
                    pill(swipe.right, toward: 1, now: now) {
                        Text(swipe.right.title)
                        Image(systemName: "chevron.right").font(.system(size: 14, weight: .semibold))
                    }.foregroundStyle(RelaySurface.background).background(Color.primary, in: Capsule())
                }
                if item.allow_other { answerButton("Other answer") }
            } else if item.questionStyle == .choices, let options = item.structuredChoices {
                // One tap answers: each choice in the agent's order, with what it means.
                VStack(spacing: 8) {
                    ForEach(options) { option in
                        let answer = OwnerQuestionStyle.Answer(label: option.label, text: nil, choiceIDs: [option.id])
                        let enabled = !blocked && item.permits(.answer, answer: nil, choiceIDs: [option.id], now: now)
                        tap { pick(answer) } label: {
                            OwnerChoiceLabel(choice: option).padding(.horizontal, 16).padding(.vertical, 8)
                                .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
                        }
                        .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 23, style: .continuous))
                        .disabled(!enabled).opacity(enabled ? 1 : 0.4)
                        .accessibilityIdentifier("Owner card choice " + option.id)
                    }
                    if item.allow_other { answerButton("Other answer") }
                }
            } else if item.kind == "question" {
                answerButton("Answer")
            }
        }
        .padding(20).frame(minHeight: 236)
    }
    private func answerButton(_ title: String) -> some View {
        tap { answering = true } label: {
            HStack(spacing: 6) { Image(systemName: "text.bubble").font(.system(size: 15)); Text(title) }
                .font(.callout.weight(.medium)).frame(maxWidth: .infinity, minHeight: 46).contentShape(Capsule())
        }.background(Color.primary.opacity(0.08), in: Capsule())
            .accessibilityIdentifier("Owner answer " + item.id)
    }
    /// A choice tapped on the card goes into the Undo window like a swipe does.
    private func pick(_ answer: OwnerQuestionStyle.Answer) {
        guard !blocked, !sliding, item.permits(.answer, answer: answer.text, choiceIDs: answer.choiceIDs, now: .now) else { return }
        decided()
        feedback(.answer, answer: answer)
        Task { await inbox.decide(item, decision: .answer, answer: answer.text, choiceIDs: answer.choiceIDs) }
    }
    /// Every button on the card. They move with it, so a swipe can end on the button it
    /// started on; that must not press it, or a swipe right from Deny would deny.
    private func tap<Label: View>(_ action: @escaping () -> Void, @ViewBuilder label: () -> Label) -> some View {
        Button {
            guard !dragging, Date.now >= suppressTapsUntil else { return }
            action()
        } label: { label() }.buttonStyle(.plain)
    }
    private func pill<Label: View>(_ side: OwnerSwipe.Side, toward direction: CGFloat, now: Date, @ViewBuilder label: () -> Label) -> some View {
        let enabled = !blocked && side.permitted(item, now: now)
        let name = ["Approve": "Queue approval", "Deny": "Queue denial"][side.title] ?? "Answer " + side.title.lowercased()
        return tap { choose(side, toward: direction) } label: {
            HStack(spacing: 6) { label() }.font(.callout.weight(.medium))
                .frame(maxWidth: .infinity, minHeight: 46).contentShape(Capsule())
        }
        .disabled(!enabled).opacity(enabled ? 1 : 0.4)
        .accessibilityLabel(side.choice.map { OwnerApprovalText.prose(OwnerApprovalText.choiceLine($0)) }
                            ?? side.answer.map { OwnerApprovalText.visible($0.label) } ?? side.title)
        .accessibilityIdentifier(name)
    }
    /// How long is left to decide or, without a deadline, how long it has waited.
    private func timing(now: Date) -> String {
        func span(_ seconds: TimeInterval) -> String {
            let minutes = max(1, Int(ceil(seconds / 60)))
            return minutes < 60 ? "\(minutes) min" : minutes < 1440 ? "\(Int((Double(minutes) / 60).rounded())) h" : "\(minutes / 1440) d"
        }
        guard let deadline = item.expires_at else { return span(now.timeIntervalSince(item.created_at)) + " ago" }
        return deadline <= now ? "Expired" : "Expires in " + span(deadline.timeIntervalSince(now))
    }
    private var answerSheet: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    OwnerApprovalPromptView(text: item.title, requestID: item.id)
                    if !inbox.supportsDecisions {
                        Text("Answering is not available on this server yet.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    OwnerAnswerControls(item: item, inbox: inbox) { answer in
                        answering = false
                        decided()
                        feedback(.answer, answer: answer)
                        Task { await inbox.decide(item, decision: .answer, answer: answer.text, choiceIDs: answer.choiceIDs) }
                    }
                }.padding(20)
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle("Answer question").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarLeading) { Button("Cancel") { answering = false } } }
        }
    }
}

/// The ways to answer a question with a tap. Typing is offered only when the
/// question may need the person's own words.
private struct OwnerAnswerControls: View {
    let item: OwnerApprovalRequest
    @ObservedObject var inbox: OwnerApprovalInbox
    let send: (OwnerQuestionStyle.Answer) -> Void
    @State private var text = ""
    @State private var ticked: Set<String> = []
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            switch item.questionStyle {
            case .yesNo(let yes, let no):
                yesNo(yes: yes, no: no)
                if item.allow_other { field("Or type another answer") }
            case .possible:
                yesNo(yes: .yes, no: .no)
                field("Or type another answer")
            case .choices:
                ForEach(item.structuredChoices ?? []) { option in
                    let answer = OwnerQuestionStyle.Answer(label: option.label, text: nil, choiceIDs: [option.id])
                    choiceButton(answer, option).accessibilityIdentifier("Owner choice " + option.id)
                }
                if item.allow_other { field("Or type another answer") }
            case .several:
                let options = item.structuredChoices ?? []
                ForEach(options) { option in
                    let on = ticked.contains(option.id)
                    Button { if on { ticked.remove(option.id) } else { ticked.insert(option.id) } } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 12) {
                            Image(systemName: on ? "checkmark.square.fill" : "square").font(.system(size: 20))
                                .foregroundStyle(on ? Color.accentColor : .secondary)
                            OwnerChoiceLabel(choice: option)
                        }.frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
                    }.buttonStyle(.plain)
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("Owner tick " + option.id)
                }
                let picked = options.map(\.id).filter(ticked.contains)
                // Words typed beside the ticks go with them where the agent allows another answer.
                let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                let words: String? = item.allow_other && !typed.isEmpty ? typed : nil
                let labels = (options.filter { ticked.contains($0.id) }.map(\.label) + [words].compactMap { $0 }).joined(separator: ", ")
                let answer = OwnerQuestionStyle.Answer(label: labels, text: words, choiceIDs: picked)
                Button { send(answer); if words != nil { text = "" } } label: { Text("Submit").frame(maxWidth: .infinity, minHeight: 36) }
                    .buttonStyle(.borderedProminent).disabled(picked.isEmpty || !permitted(answer))
                    .accessibilityIdentifier("Submit choices")
                // Words sent beside ticks go with them, as Submit sends them.
                if item.allow_other { field("Add your own words", ticked: picked.isEmpty ? nil : answer) }
            case .open:
                field("Type your answer")
            case .unavailable:
                Text("These answer options are unavailable. Refresh and try again.")
            }
        }
    }
    private func yesNo(yes: OwnerQuestionStyle.Answer, no: OwnerQuestionStyle.Answer) -> some View {
        // The same sides as the swipe.
        HStack(spacing: 12) {
            button(no, fill: AlphaTheme.red.opacity(0.14), ink: AlphaTheme.red).accessibilityIdentifier("Answer sheet no")
            button(yes, fill: .primary, ink: RelaySurface.background).accessibilityIdentifier("Answer sheet yes")
        }
    }
    private func choiceButton(_ answer: OwnerQuestionStyle.Answer, _ option: OwnerApprovalRequest.Choice) -> some View {
        let enabled = permitted(answer)
        return Button { send(answer) } label: {
            OwnerChoiceLabel(choice: option).padding(.horizontal, 16).padding(.vertical, 8)
                .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading).contentShape(Rectangle())
        }.buttonStyle(.plain).foregroundStyle(.primary)
            .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .disabled(!enabled).opacity(enabled ? 1 : 0.4)
    }
    private func button(_ answer: OwnerQuestionStyle.Answer, fill: Color, ink: Color) -> some View {
        let enabled = permitted(answer)
        // A yes/no choice keeps the agent's description under its label.
        let description = answer.choiceIDs.flatMap { ids in item.structuredChoices?.first { [$0.id] == ids }?.description }
        return Button { send(answer) } label: {
            VStack(spacing: 2) {
                Text(verbatim: OwnerApprovalText.visible(answer.label)).font(.body.weight(.medium))
                if let description {
                    Text(verbatim: OwnerApprovalText.prose(description)).font(.footnote).opacity(0.75)
                        .multilineTextAlignment(.center)
                }
            }
                .padding(.horizontal, 16).padding(.vertical, 8)
                .frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle())
        }.buttonStyle(.plain).foregroundStyle(ink).background(fill, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .disabled(!enabled).opacity(enabled ? 1 : 0.4)
    }
    @ViewBuilder private func field(_ prompt: String, ticked: OwnerQuestionStyle.Answer? = nil) -> some View {
        let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let answer = ticked ?? OwnerQuestionStyle.Answer(label: typed, text: typed, choiceIDs: nil)
        TextField(prompt, text: $text, axis: .vertical).lineLimit(2...8).padding(14)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .accessibilityIdentifier("Owner question answer")
        Button { send(answer) } label: { Text("Send answer").frame(maxWidth: .infinity, minHeight: 36) }
            .buttonStyle(.borderedProminent).disabled(!permitted(answer)).accessibilityIdentifier("Queue answer")
    }
    private func permitted(_ answer: OwnerQuestionStyle.Answer) -> Bool {
        inbox.canDecide && item.permits(.answer, answer: answer.text, choiceIDs: answer.choiceIDs, now: .now)
    }
}

/// A choice's label, with its description under it.
private struct OwnerChoiceLabel: View {
    let choice: OwnerApprovalRequest.Choice
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(verbatim: OwnerApprovalText.visible(choice.label)).font(.body.weight(.medium))
            if let description = choice.description {
                Text(verbatim: OwnerApprovalText.prose(description)).font(.footnote).foregroundStyle(.secondary)
            }
        }.multilineTextAlignment(.leading)
    }
}

/// The last decision, still unsent: a few seconds to take it back. A gated one opens its Review on its own.
private struct OwnerHeldToast: View {
    let held: OwnerApprovalInbox.Held
    let ready: Bool
    let undo: () -> Void
    let review: () -> Void
    /// The typed words lead here: long labels must not push a condition out of the toast.
    private var answer: String? {
        let labels = OwnerApprovalText.answerLabel(nil, choiceIDs: held.choiceIDs, of: held.item)
        let parts = [held.answer, labels].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
    /// Yes or No, only when that is what was picked: the person's own words are neither.
    private var side: OwnerSwipe.Side? {
        held.decision == .answer ? OwnerSwipe(held.item)?.side(answer: held.answer, choiceIDs: held.choiceIDs) : nil
    }
    private var negative: Bool { held.decision == .deny || side?.title == "No" }
    private var outcome: String {
        if held.needsConfirmation {
            return held.decision == .answer ? "Answer queued" : negative ? "Denial queued" : "Approval queued"
        }
        guard held.decision == .answer else { return negative ? "Denied" : "Approved" }
        return side.map { "Answered " + $0.title } ?? "Answered"
    }
    var body: some View {
        let color = negative ? AlphaTheme.red : AlphaTheme.green
        HStack(spacing: 10) {
            Image(systemName: negative ? "xmark.circle.fill" : "checkmark.circle.fill").font(.system(size: 20)).foregroundStyle(color)
                .accessibilityHidden(true)
            Text(outcome).font(.system(size: 15, weight: .semibold)).lineLimit(1).layoutPriority(1)
            Text(verbatim: held.decision == .answer && side == nil ? OwnerApprovalText.visible(answer ?? held.item.title) : held.item.title)
                .font(.system(size: 15)).foregroundStyle(.secondary).lineLimit(2).minimumScaleFactor(0.8)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: undo) { Text("Undo").frame(minHeight: 52).contentShape(Rectangle()) }
            if held.needsConfirmation {
                Button(action: review) { Text("Review").frame(minHeight: 52).contentShape(Rectangle()) }
                    .disabled(!ready).opacity(ready ? 1 : 0.4)
            }
        }
        .buttonStyle(.plain).font(.system(size: 15, weight: .semibold))
        .padding(.horizontal, 16).frame(height: 52)
        .background(color.opacity(0.16)).background(RelaySurface.secondary)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(color.opacity(0.32), lineWidth: 0.5))
        .padding(.horizontal, 16).padding(.bottom, 8)
        .accessibilityElement(children: .contain).accessibilityIdentifier("Queued decision toast")
        .onAppear {
            AccessibilityNotification.Announcement(outcome + (held.needsConfirmation ? ". Review to confirm, or undo." : ". Undo is available.")).post()
        }
    }
}

/// Native counterpart of the prototype request sheet. Conditions remain fully
/// visible, and both actions still prepare a separate human confirmation card.
private struct OwnerApprovalDetailView: View {
    @Environment(\.dismiss) private var dismiss
    let requestID: String
    @ObservedObject var inbox: OwnerApprovalInbox
    let routes: OwnerWhyRoutes
    let open: (RelayAgent) -> Void
    let queue: (OwnerApprovalRequest, OwnerApprovalDecision, OwnerQuestionStyle.Answer?) -> Void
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
                            if item.needsConfirmation {
                                Text("Review and confirm before your decision is sent.")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        } else if item.kind == "question", item.status == "pending", inbox.supportsDecisions {
                            OwnerAnswerControls(item: item, inbox: inbox) { queue(item, .answer, $0) }
                        }
                        if item.status != "pending" {
                            Text("This request is \(item.status).").font(.subheadline)
                        } else if !inbox.supportsDecisions {
                            Text("Owner confirmations are not available on this server yet.")
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        Divider()
                        OwnerWhySection(item: item, routes: routes, open: open)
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
        Button { queue(item, decision, nil) } label: {
            HStack(spacing: 6) {
                if decision == .deny { Image(systemName: "chevron.left") }
                Text(label)
                if decision == .approve { Image(systemName: "chevron.right") }
            }.frame(maxWidth: .infinity, minHeight: 52)
        }
        .buttonStyle(.plain).font(.body.weight(.medium))
        .foregroundStyle(decision == .deny ? AlphaTheme.red : RelaySurface.background)
        .background(decision == .deny ? AlphaTheme.red.opacity(0.14) : Color.primary, in: Capsule())
        .disabled(loading || !inbox.canDecide || !item.permits(decision, answer: nil, now: now))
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
                Text(verbatim: OwnerApprovalText.prose(question)).textSelection(.enabled)
            }
            if let note = item.note, !note.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Agent note").font(.caption).foregroundStyle(.secondary)
                    Text(verbatim: OwnerApprovalText.prose(note)).font(.subheadline).textSelection(.enabled)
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
    let routes: OwnerWhyRoutes
    let open: (RelayAgent) -> Void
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
                        if !review.answerLines.isEmpty {
                            Text("Your answer").font(.headline)
                            ForEach(Array(review.answerLines.enumerated()), id: \.offset) { _, line in
                                Text(verbatim: OwnerApprovalText.visible(line)).textSelection(.enabled)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        Text("Confirmation expires \(review.card.expires_at.formatted(date: .omitted, time: .standard)).")
                            .font(.caption).foregroundStyle(.secondary)
                        if review.card.expires_at <= timeline.date {
                            Text("This confirmation expired. Cancel and queue a fresh card.")
                        }
                        Button(label) { Task { await inbox.confirm() } }
                            .buttonStyle(.borderedProminent).tint(review.card.decision == .deny ? .red : .accentColor)
                            .disabled(inbox.busy || !review.card.validates(for: review.card.request, decision: review.card.decision,
                                                                        answer: review.answer, choiceIDs: review.choiceIDs, now: timeline.date))
                            .accessibilityIdentifier("Confirm owner decision")
                        Divider()
                        OwnerWhySection(item: review.card.request, routes: routes, open: open,
                                        warning: "Opening it takes back this queued decision.")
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

/// A short headline and readable prose, including paragraph and bullet separators.
private struct OwnerApprovalPromptView: View {
    let text: String
    let requestID: String
    var body: some View {
        let prompt = OwnerApprovalPrompt(text)
        VStack(alignment: .leading, spacing: 10) {
            Text(verbatim: prompt.headline).font(.headline)
                .accessibilityIdentifier("Owner prompt headline " + requestID)
            if let body = prompt.body {
                Text(verbatim: body).font(.body).fontWeight(.regular).lineSpacing(4)
                    .accessibilityIdentifier("Owner prompt body " + requestID)
            }
        }.fixedSize(horizontal: false, vertical: true)
    }
}
