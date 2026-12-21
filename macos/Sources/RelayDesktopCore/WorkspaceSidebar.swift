import Foundation

/// The window's left panel: Home, Sessions, Agents, Your machines and Saved views.
/// Linux and Windows read the same rows from
/// `gtk/src/models/workspace_sidebar.rs`, in the same words.
public enum WorkspaceSidebarCopy {
    public static let home = "Orchestrator"
    public static let sessions = "Sessions"
    /// Orchestrators, the agents they spawned and their tasks.
    public static let agents = "Agents"
    public static let machines = "Your machines"
    public static let savedViews = "Saved views"
    public static let noSavedViews = "Change the list, then choose Save view."
    public static let inbox = "Inbox"
    public static let settings = "Settings"
    public static let backToApp = "Back to app"
    public static let showDetails = "Show details"
    /// The saved views a first run starts with.
    public static let onTheRelay = "On the relay"
    public static let notUploaded = "Not uploaded"
    /// Sessions when there are none, and when nothing matches.
    public static let noSessions = "No sessions yet"
    public static let noSessionsDetail = "Sessions show up here as soon as you start Claude Code, Codex or another agent on this computer."
    public static let noMatches = "No sessions match"
    public static let clearSearch = "Clear search and filters"
    public static let startTag = "Start"
    public static let openAtStart = "Open at start"
    public static let opensAtStart = "Opens at start"
    public static let deleteView = "Delete view"
    public static let thisComputer = "This computer"
    /// The one row for every cloud server (an AWS private host name such as
    /// `ip-192-0-2-4`) with agents on the relay.
    public static let cloudServers = "Cloud servers"
    /// One cloud server's heading under Cloud servers: `Server 192.0.2.4`.
    public static func server(_ address: String) -> String { "Server \(address)" }
}

/// A computer with agents on the relay, as Your machines lists it.
public struct WorkspaceMachine: Identifiable, Equatable, Hashable, Sendable {
    public enum Kind: Equatable, Hashable, Sendable { case thisComputer, desktop, cloud, servers }

    /// `this` for this computer, else the roster's host name.
    public let id: String
    public let name: String
    public let kind: Kind
    /// Sessions on this computer; agents on the relay elsewhere.
    public let count: Int

    public static let thisComputerID = "this"
    public static let cloudServersID = "cloud-servers"

    public init(id: String, name: String, kind: Kind, count: Int) {
        self.id = id
        self.name = name
        self.kind = kind
        self.count = count
    }

    /// This computer first, with its session count, then every other
    /// machine in the roster by name with how many of its agents are on the
    /// relay. Spellings of one machine (`Ada-Mac-Mini`,
    /// `ada-mac-mini-desktop`) are one row under the most readable;
    /// `computerNames` are this computer's own (its name and host name), and
    /// agents there count as this computer. Every cloud server (see
    /// `serverAddress`) is one Cloud servers row.
    public static func list(computerName: String, hostNames: [String] = [], localSessions: Int,
                            roster: [RosterAgent]) -> [Self] {
        let own = Set(([computerName] + hostNames).map(key).filter { !$0.isEmpty })
        var machines: [String: (names: [String], kind: Kind, count: Int)] = [:]
        for agent in roster where agent.where != .thisComputer {
            let name = hostName(agent)
            let id = key(name)
            guard !own.contains(id) else { continue }
            if serverAddress(name) != nil {
                var entry = machines[cloudServersID] ?? ([WorkspaceSidebarCopy.cloudServers], .servers, 0)
                entry.count += 1
                machines[cloudServersID] = entry
                continue
            }
            var entry = machines[id] ?? ([], agent.where == .cloud || name == "Cloud" ? .cloud : .desktop, 0)
            entry.names.append(name)
            entry.count += 1
            machines[id] = entry
        }
        let others = machines.map { Self(id: $0.key, name: readable($0.value.names), kind: $0.value.kind, count: $0.value.count) }
            .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        let name = computerName.trimmingCharacters(in: .whitespacesAndNewlines)
        let this = Self(id: thisComputerID, name: name.isEmpty ? WorkspaceSidebarCopy.thisComputer : name,
                        kind: .thisComputer, count: localSessions)
        return [this] + others
    }

    /// One machine's key, whatever the spelling: lower case, letters and
    /// digits only, without `.local`, `-desktop`, `-desktop-<number>` or a
    /// trailing id.
    public static func key(_ name: String) -> String {
        var name = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        for suffix in [".local", ".lan"] where name.hasSuffix(suffix) { name.removeLast(suffix.count) }
        if let dash = name.lastIndex(of: "-"), name[name.index(after: dash)...].count >= 6,
           name[name.index(after: dash)...].allSatisfy(\.isNumber) {
            name = String(name[..<dash])
        }
        return withoutDesktop(name).filter { $0.isLetter || $0.isNumber }
    }

    /// A name without a trailing `-desktop` or `-desktop-<number>`
    /// (`bobs-macbook-pro-desktop-8735`), as the desktop app names its
    /// own computer.
    static func withoutDesktop(_ name: String) -> String {
        var name = Substring(name)
        if let dash = name.lastIndex(of: "-"), name.index(after: dash) < name.endIndex,
           name[name.index(after: dash)...].allSatisfy(\.isNumber),
           name[..<dash].lowercased().hasSuffix("-desktop") {
            name = name[..<dash]
        }
        if name.lowercased().hasSuffix("-desktop") { name.removeLast("-desktop".count) }
        return String(name)
    }

    /// The spelling a row shows: the one with capitals (a computer's own
    /// name, like `Ada-Mac-Mini`) with spaces for dashes, else the
    /// shortest, without `-desktop` or `-desktop-<number>`.
    static func readable(_ names: [String]) -> String {
        let trimmed = names.map(withoutDesktop)
        if let cased = trimmed.filter({ $0.contains(where: \.isUppercase) })
            .max(by: { $0.filter(\.isUppercase).count < $1.filter(\.isUppercase).count }) {
            return cased.contains(" ") ? cased : cased.replacingOccurrences(of: "-", with: " ")
        }
        return trimmed.min { $0.count < $1.count } ?? names.first ?? ""
    }

    /// The machine an agent elsewhere is listed under.
    static func hostName(_ agent: RosterAgent) -> String {
        let host = agent.host?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !host.isEmpty { return host }
        if agent.where == .cloud { return "Cloud" }
        return addressHost(agent.address) ?? "Another computer"
    }

    /// The machine in an address `name@<machine>-<id>`: `ada-mac-mini` from
    /// `ada@ada-mac-mini-229221621257396224`; Cloud for `cloud-<id>`.
    public static func addressHost(_ address: String?) -> String? {
        guard let address, let at = address.lastIndex(of: "@") else { return nil }
        var machine = String(address[address.index(after: at)...])
        if let dash = machine.lastIndex(of: "-"),
           machine[machine.index(after: dash)...].count >= 6,
           machine[machine.index(after: dash)...].allSatisfy(\.isNumber) {
            machine = String(machine[..<dash])
        }
        if machine == "cloud" { return "Cloud" }
        return machine.isEmpty ? nil : machine
    }

    /// The dotted address of a cloud server's host name: `192.0.2.4` for an
    /// AWS private host name `ip-192-0-2-4`, also with a domain
    /// (`.ec2.internal`), `-desktop` or a trailing id; nil for anything else.
    public static func serverAddress(_ name: String) -> String? {
        var host = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let dot = host.firstIndex(of: ".") { host = String(host[..<dot]) }
        if let dash = host.lastIndex(of: "-"), host[host.index(after: dash)...].count >= 6,
           host[host.index(after: dash)...].allSatisfy(\.isNumber) {
            host = String(host[..<dash])
        }
        let parts = withoutDesktop(host).split(separator: "-", omittingEmptySubsequences: false)
        guard parts.count == 5, parts[0] == "ip" else { return nil }
        let octets = parts.dropFirst()
        guard octets.allSatisfy({ !$0.isEmpty && $0.count <= 3 && $0.allSatisfy(\.isNumber) && Int($0)! <= 255 }) else { return nil }
        return octets.joined(separator: ".")
    }

    /// The roster agents this row stands for, working first, then by name;
    /// under Cloud servers, server by server.
    public func agents(in roster: [RosterAgent]) -> [RosterAgent] {
        agentGroups(in: roster).flatMap(\.agents)
    }

    /// The roster agents this row stands for, in groups: one untitled group,
    /// or under Cloud servers one group per server titled `Server <address>`,
    /// in address order.
    public func agentGroups(in roster: [RosterAgent]) -> [(title: String?, agents: [RosterAgent])] {
        guard kind != .thisComputer else { return [] }
        let order: (RosterAgent, RosterAgent) -> Bool = { lhs, rhs in
            let left = ChatActivity(agent: lhs), right = ChatActivity(agent: rhs)
            if left != right { return left < right }
            return lhs.name.localizedStandardCompare(rhs.name) == .orderedAscending
        }
        let elsewhere = roster.filter { $0.where != .thisComputer }
        guard kind == .servers else {
            let agents = elsewhere.filter { Self.key(Self.hostName($0)) == id }.sorted(by: order)
            return agents.isEmpty ? [] : [(nil, agents)]
        }
        var servers: [String: [RosterAgent]] = [:]
        for agent in elsewhere {
            if let address = Self.serverAddress(Self.hostName(agent)) { servers[address, default: []].append(agent) }
        }
        let numeric = { (address: String) in address.split(separator: ".").map { Int($0) ?? 0 } }
        return servers.keys.sorted { numeric($0).lexicographicallyPrecedes(numeric($1)) }
            .map { (WorkspaceSidebarCopy.server($0), servers[$0]!.sorted(by: order)) }
    }
}

/// One of Skip's projects, as Home's Current work and the Topics list show
/// it: what it is, the agents on it, how many chats and how many need you.
public struct WorkTopic: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let summary: String
    public let next: String?
    public let state: SkipWorkState
    public let sessions: [ProjectSession]
    /// Each harness once, in the order its first chat lists it.
    public let sources: [String]
    public let needsYou: Int
    public let updatedAt: Date?

    public var chats: Int { sessions.count }

    public init(_ project: Project) {
        id = project.id
        name = project.name
        summary = project.summary
        next = project.next.flatMap { $0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : $0 }
        state = project.state
        sessions = project.sessions
        var seen = Set<String>()
        sources = project.sessions.map(\.source).filter { !$0.isEmpty && seen.insert($0).inserted }
        needsYou = project.sessions.filter { $0.state == .needsYou }.count
        updatedAt = project.lastActiveAt.flatMap(WorkTopic.date)
    }

    /// Skip's projects, the ones that need you first, then most recent.
    public static func list(_ report: ProjectsReport?) -> [Self] {
        let topics = (report?.projects ?? []).map(Self.init)
        return topics.enumerated().sorted { lhs, rhs in
            let left = lhs.element, right = rhs.element
            if (left.needsYou > 0) != (right.needsYou > 0) { return left.needsYou > 0 }
            switch (left.updatedAt, right.updatedAt) {
            case let (l?, r?) where l != r: return l > r
            case (_?, nil): return true
            case (nil, _?): return false
            default: return lhs.offset < rhs.offset
            }
        }.map(\.element)
    }

    /// `1 chat`, `7 chats`.
    public var chatsText: String { chats == 1 ? "1 chat" : "\(chats) chats" }

    /// `now`, `5m`, `3h`, `2d`, `4w`.
    public static func age(of date: Date?, now: Date = Date()) -> String {
        guard let date else { return "" }
        let seconds = max(0, now.timeIntervalSince(date))
        if seconds < 60 { return "now" }
        if seconds < 3600 { return "\(Int(seconds / 60))m" }
        if seconds < 86_400 { return "\(Int(seconds / 3600))h" }
        if seconds < 7 * 86_400 { return "\(Int(seconds / 86_400))d" }
        return "\(Int(seconds / (7 * 86_400)))w"
    }

    static func date(_ text: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
    }
}

/// What Home tells Skip it is showing: the projects, then this computer's
/// sessions and the agents elsewhere, so a question about either has
/// something to read.
public enum HomePageText {
    public static let key = "home"
    public static let title = "Home"

    public static func describe(topics: [WorkTopic], machines: [WorkspaceMachine], liveOnRelay: Int) -> (text: String, basis: String) {
        var lines = ["Home: the person's current work across their agents."]
        if topics.isEmpty {
            lines.append("No projects reported yet.")
        } else {
            lines.append("Projects: \(topics.count).")
            for topic in topics.prefix(20) {
                var line = "- \(topic.name) (\(topic.state.rawValue), \(topic.chatsText)"
                if topic.needsYou > 0 { line += ", \(topic.needsYou) need you" }
                line += "): \(topic.summary)"
                if let next = topic.next { line += " Next: \(next)" }
                lines.append(line)
            }
        }
        let basis = lines
        lines.append("Machines:")
        for machine in machines {
            let what = machine.kind == .thisComputer ? "sessions on this computer" : "agents on the relay"
            lines.append("- \(machine.name): \(machine.count) \(what)")
        }
        lines.append("Live agents on the relay: \(liveOnRelay).")
        return (lines.joined(separator: "\n"), basis.joined(separator: "\n"))
    }
}
