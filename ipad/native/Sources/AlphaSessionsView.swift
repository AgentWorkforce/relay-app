import SwiftUI

/// The staging drawer's Sessions destination. Its parent owns navigation
/// to an authenticated chat using the selection's existing RelayAgent.
struct AlphaSessionsView: View {
    private struct Scope: Equatable {
        let workspace: String?
        let generation: Int
        let canLoad: Bool
    }

    private enum Phase {
        case loading, loaded([SessionWorkGroup]), unavailable, denied, failed

        var groups: [SessionWorkGroup] {
            if case .loaded(let groups) = self { return groups }
            return []
        }

        var notice: String? {
            switch self {
            case .unavailable: "Showing sessions by date."
            case .denied: "This account does not have access to initiative groups."
            case .failed: "Initiative groups couldn’t load. Pull to refresh."
            default: nil
            }
        }
    }

    @ObservedObject var model: RelayClient
    let onSelectSession: (AlphaSessionSelection) -> Void

    @State private var query = ""
    @State private var grouping: AlphaSessionsList.Grouping?
    @State private var show = AlphaSessionsList.Show.all
    @State private var machine = ""
    @State private var filtersOpen = false
    @State private var selectedRecord: AlphaSessionSelection?
    @State private var phase = Phase.loading
    @State private var loadedScope: Scope?
    @State private var requestID: UUID?
    @FocusState private var searchFocused: Bool

    private var scope: Scope {
        Scope(workspace: model.cloudWorkspaceID, generation: model.sessionGeneration, canLoad: model.canLoadSummaries)
    }

    private var currentPhase: Phase { loadedScope == scope ? phase : .loading }

    private var selectedGrouping: AlphaSessionsList.Grouping {
        AlphaSessionsList.grouping(requested: grouping, initiativesAvailable: initiativesAvailable)
    }

    private var initiativesAvailable: Bool {
        if case .loaded = currentPhase { return true }
        return false
    }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 15)) { timeline in
            let now = timeline.date
            let machines = model.alphaSessionsMachines(now: now)
            let selectedMachine = machine.isEmpty ? "" : machines.first { MobileMachineFilter.matches($0, selected: machine) } ?? ""
            let list = AlphaSessionsList(groups: currentPhase.groups, roster: model.alphaSessionsRoster(now: now), now: now)
            let sections = list.sections(grouping: selectedGrouping, show: show, machine: selectedMachine, query: query)

            ScrollView {
                LazyVStack(alignment: .leading, spacing: 28) {
                    if let notice = currentPhase.notice {
                        Text(notice).font(.footnote).foregroundStyle(.secondary)
                            .padding(.horizontal, 16)
                    }
                    ForEach(sections) { section in
                        sessionSection(section, now: now)
                    }
                    if sections.isEmpty {
                        emptyState(filtered: show != .all || !selectedMachine.isEmpty)
                    }
                }
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 18)
            }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                bottomBar(machines: machines, selectedMachine: selectedMachine)
            }
        }
        .background(RelaySurface.background)
        .navigationTitle("Sessions")
        .task(id: scope) {
            let requestedScope = scope
            await reload(scope: requestedScope)
            while !Task.isCancelled && requestedScope.canLoad {
                do { try await Task.sleep(for: .seconds(60)) } catch { return }
                await reload(scope: requestedScope)
            }
        }
        .refreshable {
            let requestedScope = scope
            async let groups: Void = reload(scope: requestedScope)
            await model.refresh()
            await groups
        }
        .onChange(of: scope) { previous, current in
            guard previous.workspace != current.workspace || previous.generation != current.generation else { return }
            query = ""
            grouping = nil
            show = .all
            machine = ""
            filtersOpen = false
            selectedRecord = nil
        }
        .sheet(item: $selectedRecord) { record in
            NavigationStack {
                VStack(alignment: .leading, spacing: 8) {
                    Text(record.title).font(.title2.weight(.semibold))
                    Text(record.agentName).font(.headline)
                    if let status = record.state.label { Text(status).foregroundStyle(.secondary) }
                    Spacer()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(20)
                .navigationTitle("Session")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { selectedRecord = nil }
                    }
                }
            }
            .presentationDetents([.medium, .large])
        }
    }

    private func reload(scope requestedScope: Scope) async {
        guard scope == requestedScope, !Task.isCancelled else { return }
        let request = UUID()
        if loadedScope != requestedScope {
            loadedScope = requestedScope
            phase = .loading
        } else if requestID != nil {
            return
        }
        requestID = request
        defer { if requestID == request { requestID = nil } }

        let updated: Phase
        do {
            switch try await model.loadSessionWorkGroups() {
            case .groups(let groups): updated = .loaded(groups)
            case .unavailable: updated = .unavailable
            case .denied: updated = .denied
            }
        } catch is CancellationError {
            return
        } catch {
            updated = .failed
        }
        guard requestID == request, scope == requestedScope, !Task.isCancelled else { return }
        phase = updated
    }

    @ViewBuilder
    private func emptyState(filtered: Bool) -> some View {
        if case .loading = currentPhase {
            ProgressView("Loading sessions…").frame(maxWidth: .infinity).padding(.top, 56)
        } else {
            VStack(spacing: 8) {
                Text("No sessions").font(.headline)
                if !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text("Nothing matches “\(query)”.").foregroundStyle(.secondary)
                } else if filtered {
                    Text("Nothing matches this filter.").foregroundStyle(.secondary)
                }
                if filtered {
                    Button("Show all sessions") {
                        show = .all
                        machine = ""
                    }
                    .buttonStyle(.bordered)
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.top, 56)
            .padding(.horizontal, 16)
        }
    }

    private func sessionSection(_ section: AlphaSessionsList.Section, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if section.isInitiative {
                initiativeHeader(section)
            } else {
                Text(section.title)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 16)
                    .accessibilityAddTraits(.isHeader)
            }
            ForEach(section.rows) { row in
                Button {
                    searchFocused = false
                    if row.agent != nil { onSelectSession(row) } else { selectedRecord = row }
                } label: {
                    AlphaSessionRow(row: row, now: now)
                        .padding(.horizontal, section.id == .waiting ? 12 : 16)
                        .padding(.vertical, 10)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .background {
                    if section.id == .waiting {
                        RoundedRectangle(cornerRadius: 16).fill(RelaySurface.secondary)
                    }
                }
                .padding(.horizontal, section.id == .waiting ? 16 : 0)
            }
        }
    }

    private func initiativeHeader(_ section: AlphaSessionsList.Section) -> some View {
        let title = Text(section.title).font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
        return ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                title.lineLimit(1)
                Spacer(minLength: 0)
                initiativeBadges(section)
            }
            VStack(alignment: .leading, spacing: 5) {
                title
                initiativeBadges(section)
            }
        }
        .padding(.horizontal, 16)
    }

    private func initiativeBadges(_ section: AlphaSessionsList.Section) -> some View {
        HStack(spacing: 10) {
            if section.needsYou > 0 {
                statusBadge("\(section.needsYou) needs you", color: AlphaTheme.orange)
            }
            if section.working > 0 {
                statusBadge("\(section.working) working", color: .green)
            }
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    private func statusBadge(_ title: String, color: Color) -> some View {
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 7, height: 7).accessibilityHidden(true)
            Text(title).font(.footnote.weight(.medium)).foregroundStyle(.secondary)
        }
    }

    private func bottomBar(machines: [String], selectedMachine: String) -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").accessibilityHidden(true)
                TextField("Search", text: $query)
                    .foregroundStyle(.primary)
                    .focused($searchFocused)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .onSubmit { searchFocused = false }
                if !query.isEmpty {
                    Button { query = "" } label: { Image(systemName: "xmark.circle.fill") }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear search")
                }
            }
            .foregroundStyle(.secondary)
            .padding(.horizontal, 14)
            .frame(minHeight: 48)
            .background(RelaySurface.secondary, in: Capsule())

            Button {
                searchFocused = false
                filtersOpen.toggle()
            } label: {
                Image(systemName: "gearshape.fill")
                    .font(.system(size: 21, weight: .semibold))
                    .foregroundStyle(AlphaTheme.background)
                    .frame(width: 52, height: 52)
                    .background(AlphaTheme.blue, in: Circle())
                    .shadow(color: AlphaTheme.blue.opacity(0.27), radius: 6, x: 0, y: 3)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Session filters")
            .popover(isPresented: $filtersOpen, arrowEdge: .bottom) {
                filters(machines: machines, selectedMachine: selectedMachine)
                    .presentationCompactAdaptation(.popover)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(maxWidth: 760)
        .frame(maxWidth: .infinity)
        .background(.bar)
    }

    private func filters(machines: [String], selectedMachine: String) -> some View {
        ViewThatFits(in: .vertical) {
            filterSections(machines: machines, selectedMachine: selectedMachine).fixedSize(horizontal: false, vertical: true)
            ScrollView { filterSections(machines: machines, selectedMachine: selectedMachine) }
        }
        .frame(idealWidth: 265)
    }

    private func filterSections(machines: [String], selectedMachine: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Group by").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            ForEach(AlphaSessionsList.Grouping.allCases, id: \.self) { option in
                filterChoice(option.rawValue, icon: option.icon, selected: selectedGrouping == option) { grouping = option }
                    .disabled(option == .initiative && !initiativesAvailable)
            }
            Divider().padding(.vertical, 4)
            Text("Show").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            ForEach(AlphaSessionsList.Show.allCases, id: \.self) { option in
                filterChoice(option.rawValue, icon: option.icon, selected: show == option) { show = option }
            }
            Divider().padding(.vertical, 4)
            Text("Machine").font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
                .accessibilityAddTraits(.isHeader)
            filterChoice("All machines", icon: "square.stack.3d.up", selected: selectedMachine.isEmpty) { machine = "" }
            ForEach(machines, id: \.self) { name in
                filterChoice(name, icon: "desktopcomputer", selected: selectedMachine == name) { machine = name }
            }
        }
        .padding(14)
    }

    private func filterChoice(_ title: String, icon: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button {
            action()
            filtersOpen = false
        } label: {
            HStack(spacing: 10) {
                Image(systemName: icon).frame(width: 20).accessibilityHidden(true)
                Text(title)
                Spacer(minLength: 12)
                if selected { Image(systemName: "checkmark").foregroundStyle(AlphaTheme.blue).accessibilityHidden(true) }
            }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct AlphaSessionRow: View {
    let row: AlphaSessionSelection
    let now: Date

    var body: some View {
        HStack(spacing: 12) {
            icon
            VStack(alignment: .leading, spacing: 4) {
                Text(row.title).font(.body.weight(.medium)).lineLimit(2)
                HStack(spacing: 6) {
                    Text(row.agentName).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary).lineLimit(1)
                    stateMark
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let updatedAt = row.updatedAt {
                Text(relativeTime(updatedAt))
                    .font(.subheadline.monospacedDigit()).foregroundStyle(.secondary)
                    .accessibilityLabel(updatedAt.formatted(.relative(presentation: .numeric)))
            }
            if row.unread {
                Circle().fill(AlphaTheme.blue).frame(width: 8, height: 8).accessibilityLabel("Unread messages")
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var icon: some View {
        let key = row.cli.lowercased().filter(\.isLetter)
        let artwork = UIImage(named: "Agent" + key.capitalized)
        return Group {
            if let artwork {
                Image(uiImage: artwork)
                    .renderingMode(["grok", "cursor", "opencode", "openai", "muse"].contains(key) ? .template : .original)
                    .resizable().scaledToFit()
            } else {
                Image(systemName: "terminal").font(.system(size: 17, weight: .semibold))
            }
        }
        .foregroundStyle(.primary)
        .frame(width: 25, height: 25)
        .frame(width: 40, height: 40)
        .background(RelaySurface.secondary, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var stateMark: some View {
        switch row.state {
        case .needsYou:
            Circle().fill(AlphaTheme.orange).frame(width: 8, height: 8).accessibilityLabel("Needs you")
        case .working:
            AlphaWorkingMark().accessibilityLabel("Working")
        case .completed:
            Image(systemName: "checkmark.circle.fill").font(.caption).foregroundStyle(.green)
                .accessibilityLabel("Completed")
        case .ended:
            Image(systemName: "stop.circle").font(.caption).foregroundStyle(.secondary).accessibilityLabel("Ended")
        case .offline:
            Image(systemName: "wifi.slash").font(.caption).foregroundStyle(.secondary).accessibilityLabel("Offline")
        case .idle, .unknown:
            EmptyView()
        }
    }

    private func relativeTime(_ date: Date) -> String {
        let minutes = max(0, Int(now.timeIntervalSince(date) / 60))
        switch minutes {
        case 0: return "now"
        case 1..<60: return "\(minutes)m"
        case 60..<1_440: return "\(minutes / 60)h"
        default: return "\(minutes / 1_440)d"
        }
    }
}

private struct AlphaWorkingMark: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var rotating = false

    var body: some View {
        Circle()
            .stroke(.green, style: StrokeStyle(lineWidth: 1.6, lineCap: .round, dash: [2, 2.8]))
            .frame(width: 11, height: 11)
            .rotationEffect(.degrees(rotating ? 360 : 0))
            .animation(reduceMotion ? nil : .linear(duration: 1.3).repeatForever(autoreverses: false), value: rotating)
            .onAppear { rotating = !reduceMotion }
            .onChange(of: reduceMotion) { _, value in rotating = !value }
    }
}
