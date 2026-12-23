import AppKit
import RelayDesktopCore
import SwiftUI

/// Every orchestrator, the agents it spawned and the Relay tasks they work
/// on (`tasks.tree`), grouped by agent or by task. Read while shown.
struct AgentTasksPage: View {
    @Environment(AppModel.self) private var model
    @AppStorage("AgentTasksGrouping") private var groupingRaw = TaskTreeGrouping.byAgent.rawValue
    @State private var tree: TaskTreeAnswer?
    @State private var error: String?
    @State private var loading = false
    @State private var readAt: Date?
    /// Groups the person folded, and groups whose default was applied.
    @State private var collapsed: Set<String> = []
    @State private var seen: Set<String> = []

    static let interval: Duration = .seconds(30)

    init(tree: TaskTreeAnswer? = nil) {
        _tree = State(initialValue: tree)
    }

    private var grouping: TaskTreeGrouping { TaskTreeGrouping(rawValue: groupingRaw) ?? .byAgent }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            toolbar
            Divider().overlay(CloudTheme.border)
            content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .background(CloudTheme.background)
        .task(id: model.workspaceID) {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: Self.interval)
            }
        }
    }

    private var toolbar: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Agents").zoomFont(size: 15, weight: .semibold)
                Text("Orchestrators and their tasks").zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
            }
            Spacer(minLength: 0)
            if let readAt {
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    let ago = TaskTreeOutline.compactElapsed(Int64(context.date.timeIntervalSince(readAt) * 1000))
                    Text(ago == "now" ? "Updated just now" : "Updated \(ago) ago")
                        .zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                }
            }
            Picker("Group", selection: $groupingRaw) {
                ForEach(TaskTreeGrouping.allCases) { Text($0.title).tag($0.rawValue) }
            }
            .pickerStyle(.segmented).labelsHidden().fixedSize()
            .help("Show each orchestrator with its agents' tasks, or each task with the agents working it")
            Button { Task { await load() } } label: {
                if loading { ProgressView().controlSize(.small) } else { Image(systemName: "arrow.clockwise") }
            }
            .buttonStyle(CloudControlStyle(flat: true, height: 30))
            .disabled(loading).help("Refresh").accessibilityLabel("Refresh")
        }
        .zoomPadding(.horizontal, 24).zoomPadding(.vertical, 12)
    }

    @ViewBuilder private var content: some View {
        if let tree {
            switch tree.outcome {
            case .ok where TaskTreeOutline.isEmpty(tree):
                notice("No agent tasks yet", "When an agent spawns agents for Relay tasks, they show here with their tasks.")
            case .ok:
                outline(tree)
            case .denied:
                notice("You can't see this workspace's tasks.", tree.reason)
            case .unavailable:
                notice("Your Agent Relay server doesn't show agent tasks yet.", tree.reason)
            }
        } else if let error {
            VStack(spacing: 10) {
                notice("Couldn't read agent tasks", error)
                Button("Retry") { Task { await load() } }.disabled(loading)
            }.frame(maxWidth: .infinity)
        } else if !model.client.offers(CoreMethod.tasksTree) {
            notice("Agent tasks need a newer Agent Relay", "Update Agent Relay to see agents and their tasks.")
        } else {
            ProgressView().frame(maxWidth: .infinity).zoomPadding(.top, 40)
        }
    }

    private func notice(_ title: String, _ detail: String?) -> some View {
        VStack(spacing: 6) {
            Text(title).zoomFont(size: 14, weight: .semibold)
            if let detail, !detail.isEmpty {
                Text(detail).zoomFont(.callout).foregroundStyle(CloudTheme.secondary)
                    .multilineTextAlignment(.center).textSelection(.enabled)
            }
        }
        .frame(maxWidth: 420).frame(maxWidth: .infinity).zoomPadding(.top, 48)
    }

    private func outline(_ tree: TaskTreeAnswer) -> some View {
        ScrollView {
            TaskTreeOutlineView(tree: tree, grouping: grouping, collapsed: $collapsed, seen: $seen, open: open)
                .frame(maxWidth: 760, alignment: .leading)
                .zoomPadding(.horizontal, 24).zoomPadding(.vertical, 16)
                .frame(maxWidth: .infinity)
        }
    }

    /// For each level of the row's indent, whether a guide line continues
    /// below it: a later row sits at that level before the group returns
    /// above it.
    static func guides(_ rows: [TaskTreeRow], at index: Int) -> [Bool] {
        let depth = rows[index].depth
        return (1...max(1, depth)).map { level in
            for later in rows[(index + 1)...] {
                if later.depth < level { return false }
                if later.depth == level { return true }
            }
            return false
        }
    }

    /// A task with a session on this computer opens it; otherwise the
    /// message composer opens to the agent.
    private func open(_ row: TaskTreeRow) {
        if let id = row.sessionID,
           let local = model.localSessionRows.first(where: { $0.sessionID == id }) {
            model.page = .sessions
            model.selectedLocalSession = local
            return
        }
        guard let endpoint = row.agentEndpoint, !endpoint.isEmpty else { return }
        model.messageEndpoint = endpoint
        model.isComposingMessage = true
    }

    private func load() async {
        guard model.client.offers(CoreMethod.tasksTree), !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let answer = try await model.client.tasksTree()
            guard !Task.isCancelled else { return }
            tree = answer
            error = nil
            readAt = Date()
        } catch {
            guard !Task.isCancelled else { return }
            // A failed refresh keeps the tree last read.
            if tree == nil { self.error = error.localizedDescription }
        }
    }
}

/// The groups and their rows, folded as the person left them.
struct TaskTreeOutlineView: View {
    let tree: TaskTreeAnswer
    let grouping: TaskTreeGrouping
    @Binding var collapsed: Set<String>
    @Binding var seen: Set<String>
    let open: (TaskTreeRow) -> Void

    var body: some View {
        let groups = TaskTreeOutline.groups(tree, by: grouping)
        VStack(alignment: .leading, spacing: 0) {
            if tree.source == "local" {
                Label(TaskTreeOutline.localNote, systemImage: "desktopcomputer")
                    .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(.bottom, 8)
            }
            if tree.visibility == "unavailable" {
                Label("Some agents are hidden because Agent Relay couldn't check which sessions you can see.",
                      systemImage: "eye.slash")
                    .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(.bottom, 8)
            }
            ForEach(groups) { group in
                // Done work starts folded until the person opens it.
                let folded = collapsed.contains(group.id) || (group.collapsedByDefault && !seen.contains(group.id))
                TaskTreeHeadingRow(row: group.heading, folded: folded, count: group.rows.count) {
                    seen.insert(group.id)
                    if folded { collapsed.remove(group.id) } else { collapsed.insert(group.id) }
                } open: { open(group.heading) }
                if !folded {
                    ForEach(Array(group.rows.enumerated()), id: \.element.id) { index, row in
                        TaskTreeItemRow(row: row, guides: AgentTasksPage.guides(group.rows, at: index)) { open(row) }
                    }
                }
            }
        }
    }
}

/// An orchestrator, a section or a task heading its group.
private struct TaskTreeHeadingRow: View {
    let row: TaskTreeRow
    let folded: Bool
    let count: Int
    let toggle: () -> Void
    let open: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            switch row.kind {
            case .manager(let online):
                TaskTreeAvatar(name: row.title, size: 30)
                    .overlay(alignment: .bottomTrailing) {
                        Circle().fill(online == true ? CloudTheme.success : CloudTheme.secondary.opacity(0.5))
                            .zoomFrame(width: 9, height: 9)
                            .overlay(Circle().stroke(CloudTheme.background, lineWidth: 1.5))
                    }
                    .help(online == true ? "Online" : "Offline")
            case .section:
                Image(systemName: row.title == TaskTreeOutline.done ? "checkmark.circle" : "tray")
                    .zoomFont(size: 15).foregroundStyle(CloudTheme.secondary).zoomFrame(width: 30)
            default:
                Image(systemName: "checklist").zoomFont(size: 15).foregroundStyle(CloudTheme.secondary).zoomFrame(width: 30)
            }
            Button(action: open) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(row.title).zoomFont(size: 14, weight: .medium)
                        .foregroundStyle(row.dimmed ? CloudTheme.secondary : CloudTheme.foreground).lineLimit(1)
                    if let detail = row.detail {
                        Text(detail).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                }
            }
            .buttonStyle(.plain)
            .disabled(row.kind == .section)
            .help(row.kind == .section ? "" : "Message \(row.title)")
            // A task with nothing under it has nothing to fold.
            if count > 0 {
                Button(action: toggle) {
                    Image(systemName: "chevron.down").zoomFont(size: 11, weight: .semibold)
                        .rotationEffect(.degrees(folded ? -90 : 0)).foregroundStyle(CloudTheme.secondary)
                        .zoomFrame(width: 20, height: 20).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(folded ? "Expand \(row.title)" : "Collapse \(row.title)")
                .help(folded ? "Show \(count) \(count == 1 ? "row" : "rows")" : "Hide")
            }
            Spacer(minLength: 8)
            if let accessory = row.accessory { TaskTreeAccessoryView(accessory: accessory) }
            if let trailing = row.trailing {
                Text(trailing).zoomFont(.callout).foregroundStyle(CloudTheme.secondary).monospacedDigit()
            }
        }
        .zoomPadding(.horizontal, 8).zoomPadding(.top, 10).zoomPadding(.bottom, 4)
        .contentShape(Rectangle())
    }
}

/// A task, or an agent working one, under its heading with tree guides.
private struct TaskTreeItemRow: View {
    let row: TaskTreeRow
    /// Per indent level, whether the guide continues below this row.
    let guides: [Bool]
    let open: () -> Void
    @State private var hovered = false

    static let indent: CGFloat = 26

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                TaskTreeGuides(guides: guides, indent: Self.indent)
                    .zoomFrame(width: Self.indent * CGFloat(guides.count))
                if row.kind == .agent {
                    TaskTreeAvatar(name: row.title, size: 20).opacity(row.dimmed ? 0.6 : 1)
                }
                Text(row.title).zoomFont(size: 14)
                    .foregroundStyle(row.dimmed ? CloudTheme.secondary : CloudTheme.foreground).lineLimit(1)
                if let detail = row.detail {
                    Text(detail).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                if let accessory = row.accessory { TaskTreeAccessoryView(accessory: accessory) }
            }
            .zoomFrame(height: 34)
            .zoomPadding(.horizontal, 8)
            .background(hovered ? CloudTheme.muted : .clear, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(row.sessionID != nil ? "Open this agent's session, or message it" : row.agentEndpoint.map { "Message \($0)" } ?? "")
        .accessibilityElement(children: .combine)
        .accessibilityValue(row.accessory?.label ?? "")
    }
}

/// The Codex-sidebar tree lines: a vertical guide per level, and an elbow
/// into this row.
private struct TaskTreeGuides: View {
    let guides: [Bool]
    let indent: CGFloat

    var body: some View {
        Canvas { context, size in
            var path = Path()
            let mid = size.height / 2
            for (offset, continues) in guides.enumerated() {
                let x = indent * CGFloat(offset) + 15
                let own = offset == guides.count - 1
                if own {
                    path.move(to: CGPoint(x: x, y: 0))
                    path.addLine(to: CGPoint(x: x, y: continues ? size.height : mid))
                    path.move(to: CGPoint(x: x, y: mid))
                    path.addLine(to: CGPoint(x: x + indent - 8, y: mid))
                } else if continues {
                    path.move(to: CGPoint(x: x, y: 0))
                    path.addLine(to: CGPoint(x: x, y: size.height))
                }
            }
            context.stroke(path, with: .color(CloudTheme.secondary.opacity(0.35)), lineWidth: 1)
        }
        .accessibilityHidden(true)
    }
}

private struct TaskTreeAccessoryView: View {
    let accessory: TaskTreeAccessory

    var body: some View {
        Group {
            switch accessory {
            case .pullRequest(let url, let tint):
                Button {
                    if let link = URL(string: url) { NSWorkspace.shared.open(link) }
                } label: {
                    Image(systemName: "arrow.triangle.branch").zoomFont(size: 13, weight: .semibold)
                        .foregroundStyle(color(tint))
                }
                .buttonStyle(.plain)
            case .settled:
                Image(systemName: "checkmark").zoomFont(size: 12, weight: .semibold).foregroundStyle(CloudTheme.secondary)
            case .attention(let elapsed):
                HStack(spacing: 6) {
                    if let elapsed { Text(elapsed).zoomFont(.callout).foregroundStyle(CloudTheme.secondary) }
                    RoundedRectangle(cornerRadius: 2).fill(CloudTheme.warning).zoomFrame(width: 9, height: 9)
                }
            case .working:
                RoundedRectangle(cornerRadius: 2).fill(CloudTheme.success).zoomFrame(width: 9, height: 9)
            case .waiting(let elapsed):
                if let elapsed { Text(elapsed).zoomFont(.callout).foregroundStyle(CloudTheme.secondary) }
            }
        }
        .help(accessory.label)
        .accessibilityLabel(accessory.label)
    }

    private func color(_ tint: TaskTreeAccessory.Tint) -> Color {
        switch tint {
        case .passing: return CloudTheme.success
        case .failing: return CloudTheme.danger
        case .merged: return Color.purple
        case .neutral: return CloudTheme.secondary
        }
    }
}

/// An agent's initial on a color picked from its name, so one agent keeps
/// its color everywhere.
private struct TaskTreeAvatar: View {
    let name: String
    let size: CGFloat

    private static let palette: [Color] = [.teal, .indigo, .orange, .pink, .green, .blue, .purple, .brown]

    var body: some View {
        let hue = name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xffff } % Self.palette.count
        RoundedRectangle(cornerRadius: size * 0.28, style: .continuous)
            .fill(Self.palette[hue].opacity(0.85))
            .overlay(Text(name.first.map { String($0).uppercased() } ?? "?")
                .zoomFont(size: size * 0.5, weight: .bold).foregroundStyle(.white))
            .zoomFrame(width: size, height: size)
            .accessibilityHidden(true)
    }
}
