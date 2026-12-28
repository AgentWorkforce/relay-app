import SwiftUI
import UIKit

/// Only a person's scroll changes follow mode. A growing first page or a lazy
/// stack estimating its height cannot turn following off before it reaches bottom.
struct SessionLogFollowPolicy {
    /// At or nearer than this, the reader is at the bottom.
    static let bottomDistance: CGFloat = 44
    /// Farther than this, the scroll-to-bottom button appears. The gap to
    /// `bottomDistance` keeps small movements from flickering it.
    static let awayDistance: CGFloat = 120
    private(set) var following = true
    /// Whether the scroll-to-bottom button shows.
    private(set) var showsJump = false
    mutating func userScrolled(distanceFromBottom: CGFloat) {
        following = distanceFromBottom <= Self.bottomDistance
        measured(distanceFromBottom: distanceFromBottom)
    }
    /// Any layout change: a followed log is about to be pinned, so only a
    /// reader who left the bottom can be away from it.
    mutating func measured(distanceFromBottom: CGFloat) {
        if following || distanceFromBottom <= Self.bottomDistance {
            showsJump = false
        } else if distanceFromBottom > Self.awayDistance {
            showsJump = true
        }
    }
    mutating func jumpToBottom() {
        following = true
        showsJump = false
    }
    static func bottom(height: CGFloat, viewport: CGFloat, top: CGFloat, bottom: CGFloat) -> CGFloat {
        max(-top, height - viewport + bottom)
    }
}

/// Observes the existing SwiftUI scroll view without replacing its delegate or
/// gestures. UIKit supplies actual viewport measurements on iOS 17 as well.
@MainActor final class SessionLogScrollPosition: NSObject, ObservableObject {
    /// Observed by the button alone, so scrolling never redraws the log.
    @Published private(set) var showsJump = false
    private struct WeakRow { weak var view: UIView? }
    private weak var scroll: UIScrollView?
    private weak var probe: UIView?
    private var identity = ""
    private var observations: [NSKeyValueObservation] = []
    private var rows: [String: WeakRow] = [:]
    private var policy = SessionLogFollowPolicy()
    private var anchor: (id: String, y: CGFloat)?
    private var paging: (height: CGFloat, offset: CGFloat)?
    private var scheduled = false
    private var adjusting = false
    private var loadEarlier: (() -> Void)?
    private var autoPaging = false
    private var jump: (link: CADisplayLink, started: CFTimeInterval, distance: CGFloat)?
    private static let jumpDuration: CFTimeInterval = 0.3

    func connect(_ probe: UIView, identity: String, loadEarlier: (() -> Void)? = nil) {
        var parent = probe.superview
        while let view = parent, !(view is UIScrollView) { parent = view.superview }
        guard let next = parent as? UIScrollView else { return }
        if scroll !== next || self.identity != identity {
            disconnect()
            scroll = next
            self.identity = identity
            policy = SessionLogFollowPolicy()
            anchor = nil
            paging = nil
            autoPaging = false
            observations = [
                next.observe(\.contentSize, options: [.new]) { [weak self] _, _ in MainActor.assumeIsolated { self?.schedule() } },
                next.observe(\.bounds, options: [.new]) { [weak self] _, _ in MainActor.assumeIsolated { self?.schedule() } },
                next.observe(\.contentOffset, options: [.new]) { [weak self] _, _ in MainActor.assumeIsolated { self?.offsetChanged() } }
            ]
            next.panGestureRecognizer.addTarget(self, action: #selector(panChanged))
        }
        self.probe = probe
        self.loadEarlier = loadEarlier
        schedule()
    }
    func disconnect(probe: UIView? = nil) {
        if let probe, self.probe !== probe { return }
        observations.forEach { $0.invalidate() }
        observations = []
        endJump()
        scroll?.panGestureRecognizer.removeTarget(self, action: #selector(panChanged))
        scroll = nil
        self.probe = nil
        loadEarlier = nil
    }
    func register(_ view: UIView, id: String) {
        rows[id] = WeakRow(view: view)
        schedule()
    }
    func unregister(_ view: UIView, id: String) {
        if rows[id]?.view === view { rows[id] = nil }
    }
    private var interacting: Bool {
        guard let scroll else { return false }
        return scroll.isTracking || scroll.isDragging || scroll.isDecelerating
    }
    @objc private func panChanged() { offsetChanged() }
    /// Scrolls to the newest row and follows it again.
    func scrollToBottom(animated: Bool = !UIAccessibility.isReduceMotionEnabled) {
        guard let scroll else { return }
        endJump()
        policy.jumpToBottom()
        anchor = nil
        paging = nil
        // Setting the offset also stops a fling that is still decelerating.
        let distance = max(0, bottom(scroll) - scroll.contentOffset.y)
        guard animated, distance > 1 else {
            move(scroll, to: bottom(scroll))
            schedule()
            return
        }
        // Animate only the last screens: a long log would otherwise lay out
        // every row on the way. Each frame aims at the bottom as it is then,
        // because a lazy stack corrects its height as rows appear.
        let animatedDistance = min(distance, scroll.bounds.height * 2)
        move(scroll, to: bottom(scroll) - animatedDistance)
        let link = CADisplayLink(target: self, selector: #selector(stepJump))
        jump = (link, CACurrentMediaTime(), animatedDistance)
        link.add(to: .main, forMode: .common)
        schedule()
    }
    @objc private func stepJump() {
        guard let scroll, let jump else { return endJump() }
        guard !scroll.isTracking, !scroll.isDragging else { return offsetChanged() }
        let progress = min(1, max(0, (CACurrentMediaTime() - jump.started) / Self.jumpDuration))
        let remaining = jump.distance * CGFloat(pow(1 - progress, 3))
        move(scroll, to: bottom(scroll) - remaining)
        if progress >= 1 {
            endJump()
            schedule()
        }
    }
    private func endJump() {
        jump?.link.invalidate()
        jump = nil
    }
    private func move(_ scroll: UIScrollView, to y: CGFloat) {
        adjusting = true
        scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: max(-scroll.adjustedContentInset.top, y)), animated: false)
        adjusting = false
    }
    private func offsetChanged() {
        guard !adjusting, let scroll else { return }
        if jump != nil {
            // Leftover deceleration does not count; a finger on the log does.
            guard scroll.isTracking || scroll.isDragging else { return }
            endJump()
        }
        if interacting {
            // A new gesture takes control from any completed page recovery.
            paging = nil
            policy.userScrolled(distanceFromBottom: bottom(scroll) - scroll.contentOffset.y)
            captureAnchor()
            if !policy.following, scroll.contentOffset.y + scroll.adjustedContentInset.top < 80,
               !autoPaging, let loadEarlier {
                autoPaging = true
                loadEarlier()
            }
        }
        schedule()
    }
    private func bottom(_ scroll: UIScrollView) -> CGFloat {
        SessionLogFollowPolicy.bottom(height: scroll.contentSize.height, viewport: scroll.bounds.height,
                                      top: scroll.adjustedContentInset.top, bottom: scroll.adjustedContentInset.bottom)
    }
    private func visibleY(_ view: UIView, in scroll: UIScrollView) -> CGFloat {
        view.convert(view.bounds, to: scroll).minY - scroll.bounds.minY
    }
    private func captureAnchor() {
        guard let scroll else { return }
        let visible = rows.compactMap { id, row -> (String, UIView, CGFloat)? in
            guard let view = row.view, view.window != nil, view.isDescendant(of: scroll) else { return nil }
            let frame = view.convert(view.bounds, to: scroll)
            guard frame.maxY > scroll.bounds.minY + 1, frame.minY < scroll.bounds.maxY else { return nil }
            return (id, view, frame.minY)
        }.min { $0.2 < $1.2 }
        anchor = visible.map { (id: $0.0, y: visibleY($0.1, in: scroll)) }
    }
    func beginPrepending() {
        guard let scroll else { return }
        captureAnchor()
        paging = (scroll.contentSize.height, scroll.contentOffset.y)
    }
    func finishPrepending() { autoPaging = false; schedule() }
    func schedule() {
        guard !scheduled else { return }
        scheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.scheduled = false
            self.reconcile()
            self.updateJumpButton()
        }
    }
    /// Runs only from `schedule`, after layout: publishing during a SwiftUI
    /// update is not allowed.
    private func updateJumpButton() {
        if let scroll, scroll.window != nil {
            policy.measured(distanceFromBottom: bottom(scroll) - scroll.contentOffset.y)
        }
        if showsJump != policy.showsJump { showsJump = policy.showsJump }
    }
    private func reconcile() {
        guard let scroll, scroll.window != nil, !interacting, jump == nil else { return }
        rows = rows.filter { $0.value.view != nil }
        var target = scroll.contentOffset.y
        if policy.following {
            target = bottom(scroll)
            paging = nil
        } else if let anchor, let view = rows[anchor.id]?.view, view.window != nil, view.isDescendant(of: scroll) {
            // Keep the same row at the same pixel, including partial rows.
            target += visibleY(view, in: scroll) - anchor.y
        } else if let paging {
            // A collapsed activity group can change identity as older tools
            // join it. Preserve the viewport by the inserted height instead.
            target = paging.offset + scroll.contentSize.height - paging.height
        }
        target = max(-scroll.adjustedContentInset.top, min(bottom(scroll), target))
        if abs(scroll.contentOffset.y - target) > 0.5 {
            adjusting = true
            UIView.performWithoutAnimation { scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: target), animated: false) }
            adjusting = false
        }
        // A fetch can finish before SwiftUI lays out its new prefix. Keep a
        // recovery baseline while lazy layout recycles the visible row; once
        // it is rendered again its exact pixel anchor takes over. A person's
        // next gesture releases the baseline, rather than a timing heuristic.
        if !policy.following, anchor == nil { captureAnchor() }
    }
}

/// Floats above the composer while the reader is away from the newest row.
struct SessionLogJumpButton: View {
    @ObservedObject var position: SessionLogScrollPosition
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            if position.showsJump {
                Button { position.scrollToBottom() } label: {
                    Image(systemName: "chevron.down")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(AlphaTheme.ink)
                        .frame(width: 40, height: 40)
                        .background(AlphaTheme.field, in: Circle())
                        .overlay { Circle().strokeBorder(AlphaTheme.faint.opacity(0.5), lineWidth: 1) }
                        .shadow(color: .black.opacity(0.35), radius: 8, y: 3)
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Scroll to latest message")
                .accessibilityIdentifier("Scroll to bottom")
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.8)))
            }
        }
        .animation(.easeInOut(duration: 0.2), value: position.showsJump)
        .padding(.trailing, 14)
        .padding(.bottom, 10)
    }
}

struct SessionLogScrollProbe: UIViewRepresentable {
    let position: SessionLogScrollPosition
    let identity: String
    var loadEarlier: (() -> Void)? = nil
    final class View: UIView {
        var layout: (() -> Void)?
        var cleanup: (() -> Void)?
        var rowID: String?
        override func layoutSubviews() { super.layoutSubviews(); layout?() }
        override func didMoveToWindow() { super.didMoveToWindow(); layout?() }
    }
    func makeUIView(context: Context) -> View { View() }
    func updateUIView(_ view: View, context: Context) {
        view.isUserInteractionEnabled = false
        view.layout = { [weak view] in if let view { position.connect(view, identity: identity, loadEarlier: loadEarlier) } }
        view.cleanup = { [weak view] in if let view { position.disconnect(probe: view) } }
        view.layout?()
    }
    static func dismantleUIView(_ view: View, coordinator: ()) { view.cleanup?(); view.layout = nil; view.cleanup = nil }
}

struct SessionLogRowAnchor: UIViewRepresentable {
    let position: SessionLogScrollPosition
    let id: String
    func makeUIView(context: Context) -> SessionLogScrollProbe.View { SessionLogScrollProbe.View() }
    func updateUIView(_ view: SessionLogScrollProbe.View, context: Context) {
        view.isUserInteractionEnabled = false
        if let old = view.rowID, old != id { position.unregister(view, id: old) }
        view.rowID = id
        position.register(view, id: id)
        view.layout = { position.schedule() }
        view.cleanup = { [weak view] in if let view { position.unregister(view, id: id) } }
    }
    static func dismantleUIView(_ view: SessionLogScrollProbe.View, coordinator: ()) {
        view.cleanup?(); view.layout = nil; view.cleanup = nil
    }
}
