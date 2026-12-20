import SwiftUI

/// Workspace task trees, identical to Desktop's two outline groupings.
struct AgentTasksPage: View {
    @ObservedObject var client: RelayClient
    var openAgent: (String) -> Void
    @Environment(\.scenePhase) private var scenePhase
    @AppStorage("MobileAgentTasksGrouping") private var groupingRaw = TaskTreeGrouping.byAgent.rawValue
    @State private var tree: TaskTreeAnswer?
    @State private var loading = false
    @State private var collapsed: Set<String> = []
    @State private var seen: Set<String> = []

    private var grouping: TaskTreeGrouping { TaskTreeGrouping(rawValue: groupingRaw) ?? .byAgent }

    var body: some View {
        VStack(spacing: 0) {
            Text("Orchestrators and their tasks").font(.subheadline).foregroundStyle(.secondary)
                .padding(.top, 8)
            Picker("Group", selection: $groupingRaw) {
                ForEach(TaskTreeGrouping.allCases) { Text($0.title).tag($0.rawValue) }
            }.pickerStyle(.segmented).padding()
            content
        }
        .navigationTitle("Agents")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { Task { await load() } } label: {
                    Image(systemName: "arrow.clockwise")
                }.disabled(loading).accessibilityLabel("Refresh agent tasks")
            }
        }
        .task(id: scenePhase) {
            guard scenePhase == .active else { return }
            while !Task.isCancelled {
                await load()
                do { try await Task.sleep(for: .seconds(30)) } catch { return }
            }
        }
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
        } else {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func notice(_ title: String, _ detail: String?) -> some View {
        ContentUnavailableView {
            Label(title, systemImage: "list.bullet.indent")
        } description: {
            if let detail { Text(detail) }
        } actions: {
            Button("Retry") { Task { await load() } }.disabled(loading)
        }
    }

    private func outline(_ tree: TaskTreeAnswer) -> some View {
        let groups = TaskTreeOutline.groups(tree, by: grouping)
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 8) {
                if tree.visibility == "unavailable" {
                    Text("Some agents are hidden because their visibility couldn't be checked.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                ForEach(groups) { group in
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(alignment: .top, spacing: 8) {
                            Button {
                                if collapsed.contains(group.id) { collapsed.remove(group.id) }
                                else { collapsed.insert(group.id) }
                            } label: {
                                Image(systemName: collapsed.contains(group.id) ? "chevron.right" : "chevron.down")
                                    .frame(width: 44, height: 44).font(.caption)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(group.heading.title)
                            .accessibilityValue(collapsed.contains(group.id) ? "Collapsed" : "Expanded")
                            row(group.heading).padding(.top, 10)
                        }
                        if !collapsed.contains(group.id) {
                            ForEach(group.rows) { item in
                                row(item)
                                    // Bound the indent so long explicit ancestry still fits a phone.
                                    .padding(.leading, CGFloat(min(item.depth, 6)) * 14 + 14)
                                    .padding(.vertical, 6)
                            }
                        }
                    }
                    .padding(12)
                    .background(Color(.secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
                }
            }
            .frame(maxWidth: 760, alignment: .leading)
            .padding(.horizontal, 16).padding(.vertical, 8)
            .frame(maxWidth: .infinity)
        }
        .refreshable { await load() }
        .onAppear { applyDefaults(groups) }
        .onChange(of: groups.map(\.id)) { _, _ in applyDefaults(groups) }
    }

    private func applyDefaults(_ groups: [TaskTreeGroup]) {
        for group in groups where seen.insert(group.id).inserted {
            if group.collapsedByDefault { collapsed.insert(group.id) }
        }
    }

    private func row(_ row: TaskTreeRow) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                if case .manager(let online) = row.kind {
                    Image(systemName: online == true ? "circle.fill" : "circle")
                        .font(.caption2).foregroundStyle(.secondary)
                        .accessibilityLabel(online == true ? "Online" : online == false ? "Offline" : "Presence unknown")
                }
                if let endpoint = row.agentEndpoint {
                    Button { openAgent(endpoint) } label: {
                        Text(row.title).font(row.depth == 0 ? .headline : .subheadline)
                            .foregroundStyle(row.dimmed ? .secondary : .primary)
                            .frame(minHeight: 44, alignment: .leading)
                    }.buttonStyle(.plain).accessibilityHint("Message agent")
                } else {
                    Text(row.title).font(row.depth == 0 ? .headline : .subheadline)
                        .foregroundStyle(row.dimmed ? .secondary : .primary)
                }
                Spacer(minLength: 4)
                if let trailing = row.trailing { Text(trailing).font(.caption).foregroundStyle(.secondary) }
            }
            if let detail = row.detail { Text(detail).font(.caption).foregroundStyle(.secondary) }
            if let accessory = row.accessory {
                if case .pullRequest(let url, let tint) = accessory,
                   let target = URL(string: url), target.scheme == "https", target.host != nil {
                    Link(destination: target) {
                        Label(accessory.label, systemImage: "arrow.triangle.pull")
                            .font(.caption).foregroundStyle(tintColor(tint))
                            .frame(minHeight: 44, alignment: .leading)
                    }
                } else {
                    Text(accessory.label).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func tintColor(_ tint: TaskTreeAccessory.Tint) -> Color {
        switch tint {
        case .passing: .green
        case .failing: .red
        case .merged: .purple
        case .neutral: .secondary
        }
    }

    @MainActor private func load() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        let answer = await client.readTaskTree()
        guard !Task.isCancelled else { return }
        // Refusals, malformed pages and unknown versions clear every previously shown row.
        tree = answer
    }
}
