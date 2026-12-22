import RelayDesktopCore
import SwiftUI

/// Where the Orchestrator's Running now panel is open or folded.
enum RunningNowLayout {
    static let openKey = "agent-relay.desktop.running-now-open"
    static let widthKey = "agent-relay.desktop.running-now-width"
}

/// "Running now" beside the Orchestrator (spec Part B §3.3): what waits on
/// you, then one row per work stream. `gtk/src/ui/running_now.rs` on Linux
/// and Windows.
struct RunningNowPanel: View {
    @AppStorage(RunningNowLayout.widthKey) private var width = RunningNowWidth.standard
    @State private var dragStart: Double?
    @Environment(AppModel.self) private var model
    @Binding var open: Bool

    /// Dragging the panel's left edge sets its width, kept across launches.
    private var resizeHandle: some View {
        Color.clear.zoomFrame(width: 6).contentShape(Rectangle())
            .onHover { inside in
                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
            }
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .onChanged { drag in
                    let start = dragStart ?? RunningNowWidth.clamp(width)
                    dragStart = start
                    width = RunningNowWidth.clamp(start - drag.translation.width)
                }
                .onEnded { _ in dragStart = nil })
            .accessibilityHidden(true)
    }

    var body: some View {
        let streams = RunningStream.list(model.workTopics)
        let waiting = model.ownerInbox.list.count
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text(RunningNowCopy.title).zoomFont(size: 13, weight: .medium).foregroundStyle(CloudTheme.foreground)
                Spacer(minLength: 0)
                Button { open = false } label: {
                    Image(systemName: "sidebar.right").zoomFont(size: 14).zoomFrame(width: 28, height: 28).contentShape(Rectangle())
                }
                .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary).help(RunningNowCopy.hide)
                .accessibilityLabel(RunningNowCopy.hide)
            }
            .zoomPadding(.leading, 16).zoomPadding(.trailing, 8).zoomFrame(height: 40)
            .overlay(alignment: .bottom) { Rectangle().fill(CloudTheme.hairline).frame(height: 1) }
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if waiting > 0 { waitingLine(waiting) }
                    if streams.isEmpty {
                        Text(RunningNowCopy.empty).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true).zoomPadding(8)
                    } else {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(RunningNowCopy.tasks).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                                .zoomPadding(.horizontal, 6).zoomPadding(.bottom, 4)
                            ForEach(streams) { stream in RunningStreamRow(stream: stream) }
                        }
                    }
                }
                .zoomPadding(.top, 12).zoomPadding(.horizontal, 10).zoomPadding(.bottom, 24)
            }
        }
        .zoomFrame(width: RunningNowWidth.clamp(width))
        .overlay(alignment: .leading) { resizeHandle }
        .frame(maxHeight: .infinity, alignment: .top)
        .overlay(alignment: .leading) { Rectangle().fill(CloudTheme.border).frame(width: 1) }
        .task(id: model.readIdentity) { if model.projects == nil { await model.refreshProjects() } }
    }

    /// `{n} wait on you`: opens the Inbox at the most pressing request.
    private func waitingLine(_ count: Int) -> some View {
        Button {
            if let first = OwnerInbox.ordered(model.ownerInbox.list.items).first { model.backToOwnerInbox(first.requestId) }
        } label: {
            HStack(spacing: 8) {
                RunningStatusIcon(waiting: true, done: 0)
                Text(RunningNowCopy.waiting(count)).zoomFont(size: 13, weight: .medium)
                Spacer(minLength: 0)
                Image(systemName: "arrow.right").zoomFont(size: 12)
            }
            .foregroundStyle(CloudTheme.warning)
            .zoomPadding(.horizontal, 8).zoomFrame(height: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(RunningWaitingStyle())
    }
}

/// The reopen button while the panel is folded, with the streams' count.
struct RunningNowReopen: View {
    @Environment(AppModel.self) private var model
    @Binding var open: Bool

    var body: some View {
        let count = RunningStream.list(model.workTopics).count
        Button { open = true } label: {
            Image(systemName: "sidebar.right").zoomFont(size: 14).zoomFrame(width: 28, height: 28).contentShape(Rectangle())
                .overlay(alignment: .topTrailing) {
                    if count > 0 {
                        Text(RunningNowCopy.badge(count)).zoomFont(size: 9, weight: .semibold).foregroundStyle(.white)
                            .zoomPadding(.horizontal, 3).zoomFrame(minWidth: 13, minHeight: 13)
                            .background(Capsule().fill(Color.accentColor))
                            .overlay(Capsule().stroke(CloudTheme.background, lineWidth: 2))
                            .offset(x: 4, y: -2)
                    }
                }
        }
        .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
        .help(RunningNowCopy.title).accessibilityLabel(RunningNowCopy.open(count))
    }
}

private struct RunningStreamRow: View {
    @Environment(AppModel.self) private var model
    let stream: RunningStream
    @State private var hovered = false

    var body: some View {
        Button {
            if let latest = stream.latest { _ = model.openSession(source: latest.source, sessionId: latest.sessionId) }
        } label: {
            HStack(spacing: 10) {
                RunningStatusIcon(waiting: stream.waiting > 0, done: stream.done)
                VStack(alignment: .leading, spacing: 0) {
                    Text(stream.name).zoomFont(size: 13).foregroundStyle(CloudTheme.foreground).lineLimit(1)
                    Text(stream.now).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder).lineLimit(1)
                }
                Spacer(minLength: 4)
                Text("\(stream.agents)").zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.placeholder)
            }
            .zoomPadding(.vertical, 6).zoomPadding(.leading, 7).zoomPadding(.trailing, 6)
            .zoomFrame(minHeight: 44)
            .background(hovered ? CloudTheme.hover : .clear, in: RoundedRectangle(cornerRadius: 8))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).onHover { hovered = $0 }.actionCursor()
        .help(stream.help)
        .disabled(stream.latest == nil)
    }
}

/// Waiting: a filled amber circle with a "!" cut out. Running: a green ring
/// around a pie of the share done. Each reads without colour.
struct RunningStatusIcon: View {
    let waiting: Bool
    let done: Double

    var body: some View {
        ZStack {
            if waiting {
                Circle().fill(CloudTheme.warning).frame(width: 12.5, height: 12.5)
                VStack(spacing: 1.2) {
                    Capsule().fill(CloudTheme.background).frame(width: 1.5, height: 4.5)
                    Circle().fill(CloudTheme.background).frame(width: 1.8, height: 1.8)
                }
            } else {
                Circle().stroke(CloudTheme.success, lineWidth: 1.5).frame(width: 12, height: 12)
                RunningPie(fraction: done).fill(CloudTheme.success).frame(width: 7, height: 7)
            }
        }
        .zoomFrame(width: 14, height: 14)
        .accessibilityHidden(true)
    }
}

private struct RunningPie: Shape {
    let fraction: Double
    func path(in rect: CGRect) -> Path {
        var path = Path()
        let center = CGPoint(x: rect.midX, y: rect.midY)
        path.move(to: center)
        path.addArc(center: center, radius: min(rect.width, rect.height) / 2,
                    startAngle: .degrees(-90), endAngle: .degrees(-90 + 360 * min(max(fraction, 0), 1)), clockwise: false)
        path.closeSubpath()
        return path
    }
}

private struct RunningWaitingStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Styled(configuration: configuration) }
    private struct Styled: View {
        let configuration: Configuration
        @State private var hovered = false
        var body: some View {
            configuration.label
                .background(CloudTheme.warning.opacity(hovered || configuration.isPressed ? 0.16 : 0.10),
                            in: RoundedRectangle(cornerRadius: 8))
                .onHover { hovered = $0 }
                .actionCursor()
        }
    }
}
