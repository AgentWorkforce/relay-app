import Foundation

/// The Topics list's pipeline source: the work groups the session pipeline
/// works out from evidence (contract `session-intel-work-groups/1`, pinned at
/// relayhistory-pipeline 60f8869f; goldens in `shared/work-groups/`). Groups
/// carry no titles, update times, people or assigned leads, so a topic shows
/// only what the evidence gives: the group's summary, its state, its pull
/// requests, the requests still open and its sessions nested by who spawned
/// whom. Linux and Windows read the same topics from
/// `gtk/src/models/work_groups.rs`, in the same words.
public enum WorkGroupsCopy {
    /// A group without a summary.
    public static let untitled = "Untitled work"
    /// A group the pipeline suggested from similar work, not one declared.
    public static let suggested = "Suggested"
    /// Under Topics when they come from the pipeline's work groups.
    public static let pipelineSource = "From your sessions"
    /// Under Topics when work groups are unavailable and Skip's projects show.
    public static let skipSource = "Skip's projects"
    /// A group the evidence shows finished.
    public static let completed = "Completed"
    /// Topics from the pipeline when it has no work groups for this person.
    public static let empty = "No topics from your sessions yet."
    /// A search that matches no topic.
    public static let noMatch = "No topics match."

    /// `1 open request`, `3 open requests`.
    public static func openRequests(_ count: Int) -> String {
        count == 1 ? "1 open request" : "\(count) open requests"
    }

    /// `1 session`, `4 sessions`.
    public static func sessions(_ count: Int) -> String {
        count == 1 ? "1 session" : "\(count) sessions"
    }

    /// `1 active`, `2 active`: sessions whose presence has not expired.
    public static func active(_ count: Int) -> String { "\(count) active" }

    /// A session without a display name: `codex session`.
    public static func unnamed(source: String) -> String { "\(source) session" }
}

// MARK: - The contract, as far as the panel reads it

/// One page of `GET /v1/session-intel/work-groups`. Fields the panel does
/// not show (evidence, coverage, roles, outcomes) are left undecoded.
public struct WorkGroupsPage: Decodable, Equatable, Sendable {
    public static let contract = "session-intel-work-groups/1"
    public static let contractV2 = "session-intel-work-groups/2"

    public let contract: String
    public let workspace: String
    public let snapshotId: String
    public let asOf: String
    public let groups: [WorkGroup]
    public let labels: WorkGroupLabelsState?
    public let nextCursor: String?

    public static func decode(_ data: Data) throws -> Self {
        try JSONDecoder().decode(Self.self, from: data)
    }
}

/// A session, qualified by the harness that recorded it.
public struct WorkGroupSessionRef: Decodable, Hashable, Sendable {
    public let source: String
    public let sessionId: String

    public init(source: String, sessionId: String) {
        self.source = source
        self.sessionId = sessionId
    }

    /// `source/sessionId`, unique within a workspace.
    public var key: String { "\(source)/\(sessionId)" }
}

public struct WorkGroup: Decodable, Equatable, Sendable {
    public struct Member: Decodable, Equatable, Sendable {
        public struct Presence: Decodable, Equatable, Sendable {
            public let observedAt: String
            public let expiresAt: String
        }

        public let session: WorkGroupSessionRef
        public let displayName: String?
        public let presence: Presence?
    }

    public struct Edge: Decodable, Equatable, Sendable {
        public let kind: String
        public let from: WorkGroupSessionRef
        public let to: WorkGroupSessionRef?
    }

    public struct PullRequest: Decodable, Equatable, Sendable {
        public let repository: String
        public let number: Int
    }

    public struct Decision: Decodable, Equatable, Sendable {
        public let id: String
        public let status: String
    }

    public let id: String
    public let kind: String
    public let summary: String?
    public let state: String
    public let memberCount: Int
    public let members: [Member]
    public let edges: [Edge]
    public let pullRequests: [PullRequest]
    public let decisions: [Decision]
    let raw: JSONValue

    enum CodingKeys: String, CodingKey { case id, kind, summary, state, memberCount, members, edges, pullRequests, decisions }
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        kind = try c.decode(String.self, forKey: .kind)
        summary = try c.decodeIfPresent(String.self, forKey: .summary)
        state = try c.decode(String.self, forKey: .state)
        memberCount = try c.decode(Int.self, forKey: .memberCount)
        members = try c.decode([Member].self, forKey: .members)
        edges = try c.decode([Edge].self, forKey: .edges)
        pullRequests = try c.decode([PullRequest].self, forKey: .pullRequests)
        decisions = try c.decode([Decision].self, forKey: .decisions)
        raw = try JSONValue(from: decoder)
    }
}

// MARK: - A whole traversal

/// Every page of one traversal, checked as one consistent scoped answer. A
/// page that breaks it is refused whole: nothing partial is shown.
public enum WorkGroupsTraversal {
    public enum Invalid: Error, Equatable {
        case contract, workspace, snapshot, memberCount, repeatedGroup, empty, metadata
    }

    /// The groups of `pages`, in the order the pages give them, provided
    /// every page is this contract, for `workspace`, from the first page's
    /// snapshot, and counts each group's members once.
    public static func groups(_ pages: [WorkGroupsPage], workspace: String) throws -> [WorkGroup] {
        guard let first = pages.first else { throw Invalid.empty }
        var seen = Set<String>()
        var groups: [WorkGroup] = []
        for page in pages {
            guard [WorkGroupsPage.contract, WorkGroupsPage.contractV2].contains(page.contract), page.contract == first.contract else { throw Invalid.contract }
            guard page.workspace == workspace else { throw Invalid.workspace }
            guard page.snapshotId == first.snapshotId, page.asOf == first.asOf else { throw Invalid.snapshot }
            if page.contract == WorkGroupsPage.contractV2 {
                guard let labels = page.labels, ["on", "off"].contains(labels.state), page.labels == first.labels else { throw Invalid.metadata }
            }
            for group in page.groups {
                if page.contract == WorkGroupsPage.contractV2 { try WorkGroupV2.validate(group.raw) }
                let members = Set(group.members.map(\.session))
                guard members.count == group.members.count, group.members.count == group.memberCount,
                      group.memberCount > 0 else { throw Invalid.memberCount }
                guard seen.insert(group.id).inserted else { throw Invalid.repeatedGroup }
                groups.append(group)
            }
        }
        return groups
    }
}

// MARK: - Topics

/// A session under a topic, with the sessions it spawned beneath it.
public struct WorkGroupNode: Identifiable, Equatable, Sendable {
    public let session: WorkGroupSessionRef
    public let name: String
    public let presence: WorkGroupPresence?
    public let children: [WorkGroupNode]

    public var id: String { session.key }

    /// Present only inside `[observedAt, expiresAt)`: a displayed presence
    /// goes away at its expiry without another read.
    public func isPresent(at now: Date) -> Bool {
        guard let presence else { return false }
        return presence.observedAt <= now && now < presence.expiresAt
    }

    /// This node and everything under it, parents first.
    public var flattened: [WorkGroupNode] { [self] + children.flatMap(\.flattened) }
}

/// One session in a topic's outline.
public struct WorkGroupOutlineRow: Identifiable, Equatable, Sendable {
    public let depth: Int
    public let node: WorkGroupNode

    public var id: String { node.id }
}

/// When a session was last seen and when that sighting lapses.
public struct WorkGroupPresence: Equatable, Sendable {
    public let observedAt: Date
    public let expiresAt: Date
}

/// A pull request a group's evidence names, once per repository and number.
public struct WorkGroupPullRequest: Equatable, Hashable, Sendable {
    public let repository: String
    public let number: Int

    /// `owner/repo#7`.
    public var text: String { "\(repository)#\(number)" }
}

/// One work group as the Topics list shows it.
public struct WorkGroupTopic: Identifiable, Equatable, Sendable {
    public enum State: String, Equatable, Sendable { case open, completed, unknown }

    public let id: String
    public private(set) var label: String
    public private(set) var generatedSummary: String
    private let labelExpiresAt: Date?
    private let fallbackLabel: String
    private let modelTitle: Bool
    public let expiresAt: Date?
    public let suggested: Bool
    public let state: State
    public let pullRequests: [WorkGroupPullRequest]
    /// Distinct requests still pending or reopened.
    public let openRequests: Int
    public let memberCount: Int
    /// The sessions, nested only where a spawn is evidenced; every session
    /// once, so several roots are normal and nobody is made the lead.
    public let members: [WorkGroupNode]

    public init(_ group: WorkGroup, now: Date = Date(), allowGeneratedLabels: Bool = false) {
        id = group.id
        let summary = group.summary?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        // Only an explicitly negotiated traversal enables model-authored labels.
        let display = allowGeneratedLabels ? WorkGroupV2.display(group.raw, at: now) : (title: nil as String?, summary: nil as String?)
        label = display.title ?? (summary.isEmpty ? WorkGroupsCopy.untitled : summary)
        generatedSummary = display.summary ?? ""
        labelExpiresAt = WorkGroupV2.labelExpiry(group.raw)
        fallbackLabel = summary.isEmpty ? WorkGroupsCopy.untitled : summary
        modelTitle = WorkGroupV2.isModelTitle(group.raw)
        expiresAt = group.kind == "semantic" ? WorkGroupV2.expiry(group.raw) : nil
        suggested = group.kind == "suggested" || group.kind == "semantic"
        state = State(rawValue: group.state) ?? .unknown
        var repositories = Set<String>()
        pullRequests = group.pullRequests.compactMap { pull in
            let key = "\(pull.repository.lowercased())#\(pull.number)"
            guard repositories.insert(key).inserted else { return nil }
            return WorkGroupPullRequest(repository: pull.repository, number: pull.number)
        }
        openRequests = Set(group.decisions.filter { $0.status == "pending" || $0.status == "reopened" }.map(\.id)).count
        memberCount = group.memberCount
        members = Self.tree(group)
    }

    /// A cached snapshot loses expired generated labels without another read.
    public func refreshed(at now: Date) -> Self {
        guard let labelExpiresAt, now >= labelExpiresAt else { return self }
        var topic = self
        if modelTitle { topic.label = fallbackLabel }
        topic.generatedSummary = ""
        return topic
    }

    /// Sessions present at `now`.
    public func present(at now: Date) -> Int {
        members.flatMap(\.flattened).filter { $0.isPresent(at: now) }.count
    }

    /// Every session, parents before the sessions they spawned, with how
    /// deep each sits, for a list that indents instead of nesting views.
    public var outline: [WorkGroupOutlineRow] {
        func rows(_ node: WorkGroupNode, _ depth: Int) -> [WorkGroupOutlineRow] {
            [WorkGroupOutlineRow(depth: depth, node: node)] + node.children.flatMap { rows($0, depth + 1) }
        }
        return members.flatMap { rows($0, 0) }
    }

    /// Whether a Topics search shows this topic: its label or one of its
    /// pull requests contains `search`, ignoring case; an empty search
    /// shows every topic.
    public func matches(_ search: String) -> Bool {
        let search = search.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !search.isEmpty else { return true }
        return label.localizedCaseInsensitiveContains(search)
            || pullRequests.contains { $0.text.localizedCaseInsensitiveContains(search) }
    }

    /// Open requests first, then open and unknown work, finished work last;
    /// otherwise the pipeline's own order.
    public static func list(_ groups: [WorkGroup]) -> [Self] {
        list(groups, now: Date(), allowGeneratedLabels: false)
    }

    private static func list(_ groups: [WorkGroup], now: Date, allowGeneratedLabels: Bool) -> [Self] {
        func rank(_ topic: Self) -> Int {
            if topic.openRequests > 0 { return 0 }
            return topic.state == .completed ? 2 : 1
        }
        return groups.filter { $0.kind != "semantic" }.map { Self($0, now: now, allowGeneratedLabels: allowGeneratedLabels) }.enumerated().sorted { lhs, rhs in
            let left = rank(lhs.element), right = rank(rhs.element)
            return left != right ? left < right : lhs.offset < rhs.offset
        }.map(\.element)
    }

    /// Members nested by evidenced spawn edges between two members. Roots
    /// are members nobody in the group spawned, in member order; a cycle
    /// with no such root starts at its first member. A session already
    /// placed is not repeated, so a cycle-closing edge or a second parent
    /// adds nothing. Other edge kinds never nest.
    static func tree(_ group: WorkGroup) -> [WorkGroupNode] {
        var members: [WorkGroupSessionRef: WorkGroup.Member] = [:]
        var order: [WorkGroupSessionRef] = []
        for member in group.members where members[member.session] == nil {
            members[member.session] = member
            order.append(member.session)
        }
        var children: [WorkGroupSessionRef: [WorkGroupSessionRef]] = [:]
        var spawned = Set<WorkGroupSessionRef>()
        for edge in group.edges where edge.kind == "spawn" {
            guard let to = edge.to, to != edge.from, members[edge.from] != nil, members[to] != nil,
                  !(children[edge.from]?.contains(to) ?? false) else { continue }
            children[edge.from, default: []].append(to)
            spawned.insert(to)
        }
        var placed = Set<WorkGroupSessionRef>()
        func node(_ ref: WorkGroupSessionRef) -> WorkGroupNode? {
            guard let member = members[ref], placed.insert(ref).inserted else { return nil }
            let name = member.displayName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let presence = member.presence.flatMap { presence -> WorkGroupPresence? in
                guard let observed = WorkTopicDates.parse(presence.observedAt),
                      let expires = WorkTopicDates.parse(presence.expiresAt) else { return nil }
                return WorkGroupPresence(observedAt: observed, expiresAt: expires)
            }
            return WorkGroupNode(session: ref, name: name.isEmpty ? WorkGroupsCopy.unnamed(source: ref.source) : name,
                                 presence: presence, children: (children[ref] ?? []).compactMap(node))
        }
        var roots = order.filter { !spawned.contains($0) }.compactMap(node)
        roots += order.compactMap(node)
        return roots
    }
}

extension WorkGroupTopic {
    /// The topics a `work_groups.read` answer gives for `workspace`, or nil
    /// for an unavailable or denied read, or pages that are not one
    /// consistent traversal. The caller keeps its unavailable/session view.
    public static func topics(_ answer: WorkGroupsAnswer, workspace: String, now: Date = Date()) -> [WorkGroupTopic]? {
        guard answer.outcome == .ok else { return nil }
        guard answer.negotiatedContract == nil || answer.negotiatedContract == 2 else { return nil }
        let v2 = answer.negotiatedContract == 2
        let expected = v2 ? WorkGroupsPage.contractV2 : WorkGroupsPage.contract
        let encoder = JSONEncoder()
        guard let pages = try? answer.pages.map({ try WorkGroupsPage.decode(encoder.encode($0)) }),
              pages.allSatisfy({ $0.contract == expected }),
              let groups = try? WorkGroupsTraversal.groups(pages, workspace: workspace) else { return nil }
        let labels = v2 && pages.first?.labels?.state == "on"
        return list(groups, now: now, allowGeneratedLabels: labels)
    }
}

/// Where the Topics list reads from: the pipeline's work groups when they
/// can be read for this person, else Skip's projects, labeled as Skip's.
public enum TopicsSource: Equatable, Sendable {
    case workGroups([WorkGroupTopic])
    case skipProjects

    /// Work groups only when a read succeeded; an unavailable or refused
    /// read never widens to other data, it falls back to Skip's projects.
    public init(workGroups: [WorkGroupTopic]?) {
        self = workGroups.map(Self.workGroups) ?? .skipProjects
    }

    public var label: String {
        switch self {
        case .workGroups: WorkGroupsCopy.pipelineSource
        case .skipProjects: WorkGroupsCopy.skipSource
        }
    }
}

enum WorkTopicDates {
    static func parse(_ text: String) -> Date? {
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text)
    }
}
