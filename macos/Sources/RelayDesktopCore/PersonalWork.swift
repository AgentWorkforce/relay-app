import Foundation

/// Home's **Your work** (T630): the signed-in person's work groups,
/// read-only, every session listed and a chat only where one is verifiably
/// theirs. `gtk/src/models/personal_work.rs` is the Linux and Windows
/// counterpart, in the same words; both run `shared/personal-work/cases.json`.
///
/// Work groups are `session-intel-work-groups/1` as pinned (see
/// `WorkGroups.swift`). That contract binds no group or member to a person,
/// so the view shows work only when the serving side attests person scope;
/// until then it says so, and the work stays in Topics, the workspace view.
/// A session opens only when it is on this computer (`PersonalWorkChats`);
/// every other session stays listed without a chat. Work is never dropped
/// or attributed to anyone else.
public enum PersonalWorkCopy {
    public static let title = "Your work"
    /// Attested, not read yet.
    public static let reading = "Reading your work…"
    /// Attested and read, with no work groups.
    public static let empty = "No work of yours yet."
    /// The view without an attested person scope.
    public static let unavailableScope =
        "Agent Relay can't confirm which work is yours yet. Topics in Sessions shows your workspace's work."
    /// The view when the work groups could not be read.
    public static let unavailableRead = "Your work can't be read right now."
    /// A session that is not on this computer, or not attested as the person's.
    public static let ownerNotAttested = "Agent Relay can't confirm this chat is yours, so it isn't opened here."
}

/// Who the serving side attests a work-groups answer is scoped to. The core
/// attests none today (`work_groups.read` carries no scope), so the view is
/// unavailable until it does.
public enum WorkGroupsScope: String, Equatable, Sendable {
    case person, workspace
}

/// A session on this computer that the local reader can open.
public struct PersonalWorkLocalSession: Equatable, Sendable {
    public let source: String
    public let sessionId: String
    /// The local session row's id.
    public let row: String

    public init(source: String, sessionId: String, row: String) {
        self.source = source
        self.sessionId = sessionId
        self.row = row
    }
}

/// Why a session in the view has no chat.
public enum PersonalWorkNoChat: String, Equatable, Sendable {
    /// Not on this computer, and nothing attests the chat is the person's.
    case ownerNotAttested = "owner_not_attested"
}

/// What opening a session in the view does.
public enum PersonalWorkChat: Equatable, Sendable {
    /// Opens the local session row in the reader.
    case local(row: String)
    /// Lists the session without a chat.
    case none(PersonalWorkNoChat)
}

/// Which sessions open as the person's chats. Only sessions on this
/// computer do, matched by harness and id. The roster is taken but binds
/// nothing: a roster agent's `is_self` and `owner_hash` come from metadata
/// its registering client publishes, so they attest no ownership. An
/// attested binding belongs here, and has to change the shared cases'
/// `roster-self-is-not-attested` on purpose.
public struct PersonalWorkChats: Sendable {
    private let local: [WorkGroupSessionRef: String]

    public init(local: [PersonalWorkLocalSession], roster: [RosterAgent]) {
        var rows: [WorkGroupSessionRef: String] = [:]
        for session in local {
            let key = WorkGroupSessionRef(source: session.source, sessionId: session.sessionId)
            if rows[key] == nil { rows[key] = session.row }
        }
        self.local = rows
    }

    public func chat(for session: WorkGroupSessionRef) -> PersonalWorkChat {
        local[session].map { .local(row: $0) } ?? .none(.ownerNotAttested)
    }
}

/// One session under a topic, in outline order.
public struct PersonalWorkSession: Identifiable, Equatable, Sendable {
    public let depth: Int
    public let node: WorkGroupNode
    public let chat: PersonalWorkChat

    public var id: String { node.id }
}

/// One work group with every session it lists.
public struct PersonalWorkTopic: Identifiable, Equatable, Sendable {
    public let topic: WorkGroupTopic
    public let sessions: [PersonalWorkSession]

    public var id: String { topic.id }
}

/// What the view shows.
public enum PersonalWorkView: Equatable, Sendable {
    /// Attested, but nothing read for this person and workspace yet.
    case reading
    /// Not attested as this person's work: nothing is shown.
    case unavailableScope
    /// Unavailable, refused or inconsistent: nothing wider is shown.
    case unavailableRead
    case ok([PersonalWorkTopic])
}

public enum PersonalWork {
    /// The view for `identity` (`site|account|workspace`, signed in to
    /// `workspace`): nothing without an attested person `scope`; nothing
    /// read for another identity (`workGroupsIdentity`); nothing when the
    /// last read for it failed (`readFailed`); nothing until `answer` was
    /// read; nothing wider than one consistent traversal for `workspace`;
    /// else every group with every session, each with the chat `chats`
    /// gives it.
    public static func view(scope: WorkGroupsScope?, answer: WorkGroupsAnswer?, readFailed: Bool,
                            workspace: String, identity: String, workGroupsIdentity: String,
                            chats: @autoclosure () -> PersonalWorkChats) -> PersonalWorkView {
        guard scope == .person else { return .unavailableScope }
        guard workGroupsIdentity == identity else { return .reading }
        guard !readFailed else { return .unavailableRead }
        guard let answer else { return .reading }
        guard let topics = WorkGroupTopic.topics(answer, workspace: workspace) else { return .unavailableRead }
        let chats = chats()
        return .ok(topics.map { topic in
            PersonalWorkTopic(topic: topic, sessions: topic.outline.map {
                PersonalWorkSession(depth: $0.depth, node: $0.node, chat: chats.chat(for: $0.node.session))
            })
        })
    }
}
