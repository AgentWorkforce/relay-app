import Foundation

struct AlphaSessionSelection: Identifiable {
    enum RouteKey: Hashable {
        case recorded(SessionWorkGroupRef)
        case agent(String)
    }

    enum State: Int {
        case needsYou, working, completed, ended, idle, offline, unknown

        var label: String? {
            switch self {
            case .needsYou: "Needs you"
            case .working: "Working"
            case .completed: "Completed"
            case .ended: "Ended"
            case .idle: "Idle"
            case .offline: "Offline"
            case .unknown: nil
            }
        }
    }

    let routeKey: RouteKey
    /// A current workspace route, resolved by session identity. Historical
    /// members can have a recorded identity without a messaging route.
    let agent: RelayAgent?
    let title: String
    let agentName: String
    let cli: String
    let machine: String
    let unread: Bool
    let state: State
    let updatedAt: Date?
    let preview: String?

    var id: RouteKey { routeKey }
}

struct AlphaSessionsList {
    enum Grouping: String, CaseIterable {
        case initiative = "Initiative"
        case date = "Date"

        var icon: String {
            switch self {
            case .initiative: "square.stack.3d.up"
            case .date: "calendar"
            }
        }
    }

    enum Show: String, CaseIterable {
        case all = "All sessions"
        case needsYou = "Needs you"
        case working = "Working"
        case unread = "Unread"

        var icon: String {
            switch self {
            case .all: "tray.full"
            case .needsYou: "exclamationmark.circle"
            case .working: "circle.dotted"
            case .unread: "envelope.badge"
            }
        }

        func includes(_ session: AlphaSessionSelection) -> Bool {
            switch self {
            case .all: true
            case .needsYou: session.state == .needsYou
            case .working: session.state == .working
            case .unread: session.unread
            }
        }
    }

    struct Section: Identifiable {
        enum ID: Hashable { case group(String), loose, waiting, today, yesterday, earlier, undated }

        let id: ID
        let title: String
        let rows: [AlphaSessionSelection]

        var isInitiative: Bool {
            if case .group = id { return true }
            return false
        }

        var needsYou: Int { rows.filter { $0.state == .needsYou }.count }
        var working: Int { rows.filter { $0.state == .working }.count }
    }

    struct RosterEntry {
        let agent: RelayAgent
        let model: AgentRowModel
        let cli: String
        let lastActivity: Date?

        var ref: SessionWorkGroupRef? {
            let provider = Self.provider(agent.statedCLI)
            guard !provider.isEmpty else { return nil }
            return SessionWorkGroupRef(source: provider, sessionId: agent.sessionID)
        }

        static func provider(_ name: String) -> String {
            switch name.lowercased() {
            case "claude", "claudecode", "claude-code", "claude_code": "claude"
            default: name.lowercased()
            }
        }

        var state: AlphaSessionSelection.State {
            if model.status == .waiting { return .needsYou }
            switch model.activity {
            case .working: return .working
            case .idle: return .idle
            case .offline: return .offline
            case nil: return .unknown
            }
        }

        var selection: AlphaSessionSelection {
            AlphaSessionSelection(routeKey: .agent(agent.id),
                                  agent: agent, title: model.title ?? "Session", agentName: model.name,
                                  cli: cli, machine: model.machine ?? "", unread: model.unread,
                                  state: state, updatedAt: lastActivity, preview: model.summary)
        }
    }

    let groups: [SessionWorkGroup]
    let roster: [RosterEntry]
    let now: Date

    static func grouping(requested: Grouping?, initiativesAvailable: Bool) -> Grouping {
        initiativesAvailable ? (requested ?? .initiative) : .date
    }

    func sections(grouping: Grouping, show: Show, machine: String, query: String,
                  calendar: Calendar = .current) -> [Section] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let agentQuery = query.hasPrefix("@") ? String(query.dropFirst()) : nil
        func includes(_ row: AlphaSessionSelection, initiative: String = "") -> Bool {
            guard show.includes(row), MobileMachineFilter.matches(row.machine, selected: machine) else { return false }
            if let agentQuery {
                return agentQuery.isEmpty || [row.agentName, row.agent?.name ?? ""]
                    .contains { $0.localizedStandardContains(agentQuery) }
            }
            return query.isEmpty || [row.title, row.agentName, row.preview ?? "", row.machine, row.cli, initiative]
                .contains { $0.localizedStandardContains(query) }
        }

        let rosterByRef = Dictionary(grouping: roster.compactMap { entry in entry.ref.map { ($0, entry) } }, by: \.0)
        var groupedAgentIDs = Set<String>()
        let initiatives = groups.compactMap { group -> Section? in
            let title = group.summary.map(AgentRowModel.oneLine).flatMap { $0.isEmpty ? nil : $0 } ?? "Untitled work"
            let requests = Set(group.decisions.filter { $0.status == "pending" || $0.status == "reopened" }
                .flatMap(\.evidence).filter { $0.kind == "request" || $0.kind == "reopened" }.map(\.session))
            let rows = group.members.compactMap { member -> AlphaSessionSelection? in
                let ref = SessionWorkGroupRef(source: RosterEntry.provider(member.session.source), sessionId: member.session.sessionId)
                let matches = (rosterByRef[ref] ?? []).map(\.1).filter {
                    member.registrationRef == nil || $0.agent.registrationID == member.registrationRef
                }
                let entry = matches.count == 1 ? matches.first : nil
                if let entry { groupedAgentIDs.insert(entry.agent.id) }
                let row = selection(member, title: title, needsYou: requests.contains(member.session), entry: entry)
                return includes(row, initiative: title) ? row : nil
            }
            return rows.isEmpty ? nil : Section(id: .group(group.id), title: title, rows: rows.sorted(by: Self.byUrgency))
        }
        let loose = roster.filter { !groupedAgentIDs.contains($0.agent.id) }
            .map(\.selection).filter { includes($0) }

        if grouping == .date {
            return dateSections(initiatives.flatMap(\.rows) + loose, calendar: calendar)
        }
        let ordered = initiatives.filter { $0.needsYou > 0 } + initiatives.filter { $0.needsYou == 0 }
        guard !loose.isEmpty else { return ordered }
        return ordered + [Section(id: .loose, title: initiatives.isEmpty ? "Sessions" : "Other sessions",
                                  rows: loose.sorted(by: Self.byUrgency))]
    }

    private func selection(_ member: SessionWorkGroup.Member, title: String, needsYou: Bool,
                           entry: RosterEntry?) -> AlphaSessionSelection {
        let live = entry?.selection
        let name = member.displayName.map(AgentRowModel.oneLine) ?? ""
        let state: AlphaSessionSelection.State
        if needsYou || member.humanDecision == "pending" || live?.state == .needsYou {
            state = .needsYou
        } else if member.lifecycle == "ended" || member.outcome == "succeeded" {
            state = member.outcome == "failed" || member.outcome == "cancelled" ? .ended : .completed
        } else if let live, live.state == .working || live.state == .idle {
            state = live.state
        } else if member.lifecycle == "running", member.presence?.isCurrent(at: now) == true {
            state = .working
        } else {
            state = live?.state ?? .unknown
        }
        let evidenceTime = member.membershipEvidence.map(\.observedAt).max()
        let updatedAt = [evidenceTime, member.presence?.observedAt, live?.updatedAt].compactMap { $0 }.max()
        return AlphaSessionSelection(routeKey: .recorded(member.session), agent: entry?.agent,
                                     title: entry?.model.title ?? title,
                                     agentName: live?.agentName ?? (name.isEmpty ? "Unknown agent" : name),
                                     cli: live?.cli ?? member.session.source, machine: live?.machine ?? "",
                                     unread: live?.unread ?? false, state: state, updatedAt: updatedAt, preview: live?.preview)
    }

    private func dateSections(_ rows: [AlphaSessionSelection], calendar: Calendar) -> [Section] {
        let today = calendar.startOfDay(for: now)
        let yesterday = calendar.date(byAdding: .day, value: -1, to: today) ?? today
        var seen = Set<AlphaSessionSelection.RouteKey>()
        let unique = rows.sorted(by: Self.byUrgency).filter { seen.insert($0.id).inserted }
        let buckets = Dictionary(grouping: unique) { row -> Section.ID in
            if row.state == .needsYou { return .waiting }
            guard let date = row.updatedAt else { return .undated }
            if date >= today { return .today }
            return date >= yesterday ? .yesterday : .earlier
        }
        let labels: [(Section.ID, String)] = [
            (.waiting, "Waiting for you"), (.today, "Today"), (.yesterday, "Yesterday"),
            (.earlier, "Earlier"), (.undated, "Unknown date"),
        ]
        return labels.compactMap { id, title in
            buckets[id].map { Section(id: id, title: title, rows: $0.sorted(by: Self.byRecency)) }
        }
    }

    private static func byUrgency(_ left: AlphaSessionSelection, _ right: AlphaSessionSelection) -> Bool {
        func rank(_ row: AlphaSessionSelection) -> Int { min(row.state.rawValue, 2) }
        return rank(left) == rank(right) ? byRecency(left, right) : rank(left) < rank(right)
    }

    private static func byRecency(_ left: AlphaSessionSelection, _ right: AlphaSessionSelection) -> Bool {
        let leftDate = left.updatedAt ?? .distantPast
        let rightDate = right.updatedAt ?? .distantPast
        if leftDate != rightDate { return leftDate > rightDate }
        return left.agentName.localizedStandardCompare(right.agentName) == .orderedAscending
    }
}

extension RelayClient {
    func alphaSessionsRoster(now: Date) -> [AlphaSessionsList.RosterEntry] {
        struct PeerSession: Hashable {
            let name: String
            let sessionID: String
        }
        func peer(_ agent: RelayAgent) -> PeerSession { PeerSession(name: agent.name, sessionID: agent.sessionID) }
        func isSession(_ agent: RelayAgent) -> Bool {
            !agent.isHuman && agent.source != .channel && !agent.sessionID.isEmpty
        }
        let registered = relayAgents.filter(isSession)
        let registeredPeers = Set(registered.map(peer))
        let knownConversations = conversations.filter { isSession($0) && !hiddenConversationIDs.contains($0.id) }
        let messageTimes = Dictionary(knownConversations.compactMap { agent in
            agent.lastMessageAt.map { (peer(agent), $0) }
        }, uniquingKeysWith: max)

        return (registered + knownConversations.filter { !registeredPeers.contains(peer($0)) }).map { agent in
            let lastActivity = [loadedLastEventAt(for: agent), agent.activityUpdatedAt, messageTimes[peer(agent)]]
                .compactMap { $0 }.map { min($0, now) }.max()
            return AlphaSessionsList.RosterEntry(agent: agent, model: rowModel(for: agent, now: now),
                                                cli: displayCLI(for: agent), lastActivity: lastActivity)
        }
    }

    func alphaSessionsMachines(now: Date) -> [String] {
        let onlineNodes = spawnNodes.map { $0.machine.isEmpty ? $0.name : $0.machine }
        let onlineAgents = relayAgents.filter { !$0.isHuman && $0.isReachable(at: now) }.map(\.machine)
        return MobileMachineFilter.options(onlineNodes + onlineAgents)
    }
}
