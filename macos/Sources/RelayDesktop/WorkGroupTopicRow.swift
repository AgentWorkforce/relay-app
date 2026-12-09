import RelayDesktopCore
import SwiftUI

/// One of the pipeline's work groups, as the Topics list shows it: its
/// summary, whether it was suggested or is finished, its pull requests, its
/// sessions and how many are active, and the requests still open. Opens to
/// its sessions, indented under the session that spawned them. As
/// `WorkTopicRow` for Skip's projects; `gtk/src/models/work_groups.rs` has
/// the same words for Linux and Windows.
struct WorkGroupTopicRow: View {
    let topic: WorkGroupTopic
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @State private var open = false
    @State private var missing: String?

    var body: some View {
        // Presence lapses at its expiry without another read.
        TimelineView(.periodic(from: .now, by: 30)) { context in
            VStack(alignment: .leading, spacing: 0) {
                Button { open.toggle() } label: { header(now: context.date) }
                    .buttonStyle(NavButtonStyle(kind: .sidebar))
                    .accessibilityValue(open ? "Expanded" : "Collapsed")
                if open {
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(topic.outline) { row in
                            Button {
                                let session = row.node.session
                                missing = model.openSession(source: session.source, sessionId: session.sessionId)
                                    ? nil : row.id
                            } label: { member(row, now: context.date) }
                                .buttonStyle(NavButtonStyle(kind: .sidebar))
                        }
                    }
                    .zoomPadding(.horizontal, 14).zoomPadding(.bottom, 12)
                }
            }
        }
    }

    private func header(now: Date) -> some View {
        VStack(alignment: .leading, spacing: zoom.scale(6)) {
            HStack(alignment: .firstTextBaseline, spacing: zoom.scale(6)) {
                Text(topic.label).zoomFont(size: 14, weight: .semibold).lineLimit(2)
                    .multilineTextAlignment(.leading).foregroundStyle(CloudTheme.foreground)
                Spacer(minLength: 8)
                if topic.suggested { tag(WorkGroupsCopy.suggested) }
                if topic.state == .completed { tag(WorkGroupsCopy.completed) }
            }
            if !topic.pullRequests.isEmpty {
                Label(topic.pullRequests.map(\.text).joined(separator: ", "), systemImage: "arrow.triangle.pull")
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).lineLimit(1)
            }
            HStack(spacing: zoom.scale(6)) {
                Text(WorkGroupsCopy.sessions(topic.memberCount))
                let present = topic.present(at: now)
                if present > 0 {
                    Circle().fill(CloudTheme.success).zoomFrame(width: 7, height: 7)
                    Text(WorkGroupsCopy.active(present))
                }
                Spacer(minLength: 0)
                if topic.openRequests > 0 {
                    Label("\(topic.openRequests)", systemImage: "exclamationmark.triangle")
                        .zoomFont(size: 12, weight: .medium)
                        .foregroundStyle(CloudTheme.warning)
                        .help(WorkGroupsCopy.openRequests(topic.openRequests))
                        .accessibilityLabel(WorkGroupsCopy.openRequests(topic.openRequests))
                }
            }
            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
        }
        .zoomPadding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func tag(_ text: String) -> some View {
        Text(text).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            .zoomPadding(.horizontal, 6).zoomPadding(.vertical, 2)
            .background(Capsule().stroke(CloudTheme.border, lineWidth: 1))
    }

    private func member(_ row: WorkGroupOutlineRow, now: Date) -> some View {
        let present = row.node.isPresent(at: now)
        return HStack(alignment: .top, spacing: 8) {
            AgentIconView(source: row.node.session.source, size: 16)
            VStack(alignment: .leading, spacing: 2) {
                Text(row.node.name).zoomFont(size: 12, weight: .medium).lineLimit(1).foregroundStyle(CloudTheme.foreground)
                if missing == row.id {
                    Text(HomeCopy.notOnThisComputer).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                }
            }
            Spacer(minLength: 4)
            if present {
                Circle().fill(CloudTheme.success).zoomFrame(width: 7, height: 7)
                    .accessibilityLabel(WorkGroupsCopy.active(1))
            }
        }
        .zoomPadding(.vertical, 6).zoomPadding(.horizontal, 6)
        .padding(.leading, zoom.scale(CGFloat(min(row.depth, 6) * 14)))
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}
