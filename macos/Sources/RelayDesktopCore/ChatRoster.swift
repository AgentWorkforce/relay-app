import Foundation

/// The Chat picker combines local history with the current workspace roster.
public enum ChatActivity: Int, CaseIterable, Comparable {
    case working, idle, offline, ended

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }

    public var title: String {
        switch self {
        case .working: return "Working"
        case .idle: return "Idle"
        case .offline: return "Offline"
        case .ended: return "Ended"
        }
    }

    public init(session: LocalSession?, work: WorkState?, lastActivity: Int64?, now: Int64) {
        guard let session, session.running != false else { self = .ended; return }
        guard session.live else { self = .offline; return }
        switch work {
        case .working, .waiting: self = .working
        case .idle, .completed: self = .idle
        default: self = lastActivity.map { $0 >= now - 120_000 } == true ? .working : .idle
        }
    }

    public init(agent: RosterAgent) {
        if agent.liveness == .offline { self = .offline }
        else if let turn = agent.activity?.turn { self = turn == .working ? .working : .idle }
        else { self = agent.liveness == .live ? .working : .idle }
    }
}

public enum ChatStatusFilter: String, CaseIterable, Hashable {
    case running = "Running"
    case working = "Working"
    case idle = "Idle"
    case all = "All sessions"

    public func includes(_ activity: ChatActivity) -> Bool {
        switch self {
        case .running: return activity != .ended
        case .working: return activity == .working
        case .idle: return activity == .idle
        case .all: return true
        }
    }
}

/// The workspace identity of a T3 thread. The roster's address can be
/// reassigned, so a selection also carries the thread and owner it showed.
public struct T3ChatPeer: Hashable, Sendable {
    public let address: String
    public let sessionID: String
    public let ownerHash: String
    public static let unavailable = "This T3 Code thread is offline or no longer available."
    public static let composerNote = "Sent from your Agent Relay account to this T3 Code thread."

    public init?(_ agent: RosterAgent) {
        guard agent.kind == "agent", agent.where == .otherDesktop, agent.provider == "t3",
              let address = agent.address, address == address.trimmingCharacters(in: .whitespacesAndNewlines),
              let at = address.lastIndex(of: "@"), at != address.startIndex, address.index(after: at) != address.endIndex,
              let sessionID = agent.sessionId, Self.isThreadID(sessionID),
              let ownerHash = agent.ownerHash, !ownerHash.isEmpty else { return nil }
        self.address = address
        self.sessionID = sessionID
        self.ownerHash = ownerHash
    }

    public func isAvailable(in recipient: Recipient) -> Bool {
        guard recipient.known, let agent = recipient.agent, agent.liveness != .offline else { return false }
        return Self(agent) == self
    }

    private static func isThreadID(_ id: String) -> Bool {
        let parts = id.split(separator: "/", omittingEmptySubsequences: false)
        return parts.count == 2 && parts.allSatisfy { part in
            (1...128).contains(part.utf8.count) && part.utf8.allSatisfy { byte in
                (48...57).contains(byte) || (65...90).contains(byte) || (97...122).contains(byte)
                    || [45, 46, 58, 95].contains(byte)
            }
        }
    }
}

public struct ChatAgent: Identifiable {
    public enum ID: Hashable {
        case local(String)
        case elsewhere(String)
        case t3Peer(T3ChatPeer)
    }

    public enum Destination {
        case local(LocalSessionRow)
        case elsewhere(RosterAgent, address: String)
    }

    public let destination: Destination
    public let activity: ChatActivity
    public let summary: String
    private let lastActivity: Int64?

    public var id: ID {
        switch destination {
        case .local(let row): return .local(row.id)
        case .elsewhere(_, let address): return t3Peer.map(ID.t3Peer) ?? .elsewhere(address)
        }
    }

    public var name: String {
        switch destination {
        case .local(let row): return row.relay?.registration?.alias ?? row.relay?.registration?.name ?? row.title
        case .elsewhere(let agent, _): return agent.name
        }
    }

    public var source: String {
        switch destination {
        case .local(let row): return row.iconSource
        case .elsewhere(let agent, _): return agent.provider ?? ""
        }
    }

    public var machine: String {
        switch destination {
        case .local: return "This computer"
        case .elsewhere(let agent, _): return agent.host ?? "Cloud"
        }
    }

    public var project: String {
        switch destination {
        case .local(let row): return row.project
        case .elsewhere(let agent, _): return agent.activity?.repo ?? ""
        }
    }

    public var isLocal: Bool {
        if case .local = destination { return true }
        return false
    }

    public var isYours: Bool {
        if case .elsewhere(let agent, _) = destination { return agent.isSelf }
        return true
    }

    public var t3Peer: T3ChatPeer? {
        guard case .elsewhere(let agent, _) = destination else { return nil }
        return T3ChatPeer(agent)
    }

    public var visibleByDefault: Bool {
        isYours || (t3Peer != nil && activity != .offline)
    }

    public var threadTitle: String? {
        guard t3Peer != nil, case .elsewhere(let agent, _) = destination else { return nil }
        return agent.description.isEmpty || agent.description == agent.name ? nil : agent.description
    }

    public var relayNames: [String] {
        switch destination {
        case .local(let row):
            guard let registration = row.relay?.registration else { return [] }
            return [registration.name, registration.alias].compactMap { $0 }
        case .elsewhere(let agent, _): return [agent.name]
        }
    }

    public func matches(_ query: String) -> Bool {
        guard !query.isEmpty else { return true }
        let title: String
        switch destination {
        case .local(let row): title = row.title
        case .elsewhere(let agent, let address): title = "\(agent.description) \(address)"
        }
        return [name, title, source, source.replacingOccurrences(of: "-", with: " "), project, machine, summary].contains { $0.localizedCaseInsensitiveContains(query) }
    }

    public static func list(rows: [LocalSessionRow], roster: [RosterAgent], localAgents: [LocalAgent],
                            summaries: [String: String], now: Int64) -> [Self] {
        let work = Dictionary(localAgents.compactMap { agent in
            agent.spawn.map { (agent.target, $0.work.state) }
        }, uniquingKeysWith: { first, _ in first })
        let local = rows.map { row in
            let last = [row.upload?.lastActivityMs, row.relay?.updatedAtMs].compactMap { $0 }.max()
            return Self(destination: .local(row),
                        activity: ChatActivity(session: row.relay, work: row.relay.flatMap { work[$0.target] }, lastActivity: last, now: now),
                        summary: summaries[row.id] ?? "", lastActivity: last)
        }
        let localAddresses = Set(rows.compactMap { $0.relay?.registration?.address })
        let localUploads = Set(rows.compactMap { $0.upload?.sessionId })
        var addresses = Set<String>()
        let elsewhere = roster.compactMap { agent -> Self? in
            guard agent.kind == "agent", agent.where != .thisComputer,
                  agent.provider != "t3" || T3ChatPeer(agent) != nil,
                  !(agent.isSelf && agent.sessionId.map { localUploads.contains($0) } == true),
                  let address = agent.address, !address.isEmpty, !localAddresses.contains(address),
                  addresses.insert(address).inserted else { return nil }
            return Self(destination: .elsewhere(agent, address: address), activity: ChatActivity(agent: agent),
                        summary: agent.activity?.doing ?? "", lastActivity: agent.activity?.updatedMs.map { min($0, now) })
        }
        return local.sorted(by: precedes) + elsewhere.sorted(by: precedes)
    }

    private static func precedes(_ lhs: Self, _ rhs: Self) -> Bool {
        if lhs.activity != rhs.activity { return lhs.activity < rhs.activity }
        let lhsBucket = lhs.lastActivity.map { $0 / 300_000 } ?? Int64.min
        let rhsBucket = rhs.lastActivity.map { $0 / 300_000 } ?? Int64.min
        if lhsBucket != rhsBucket { return lhsBucket > rhsBucket }
        return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
    }
}
