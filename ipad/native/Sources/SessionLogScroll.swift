import SwiftUI
import UIKit

/// Only a person's scroll changes follow mode. A growing first page or a lazy
/// stack estimating its height cannot turn following off before it reaches bottom.
struct SessionLogFollowPolicy {
    private(set) var following = true
    mutating func userScrolled(distanceFromBottom: CGFloat) {
        following = distanceFromBottom <= 44
    }
    static func bottom(height: CGFloat, viewport: CGFloat, top: CGFloat, bottom: CGFloat) -> CGFloat {
        max(-top, height - viewport + bottom)
    }
}

/// Observes the existing SwiftUI scroll view without replacing its delegate or
/// gestures. UIKit supplies actual viewport measurements on iOS 17 as well.
@MainActor final class SessionLogScrollPosition: NSObject {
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
    private func offsetChanged() {
        guard !adjusting, let scroll else { return }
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
        }
    }
    private func reconcile() {
        guard let scroll, scroll.window != nil, !interacting else { return }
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
