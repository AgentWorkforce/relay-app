import Foundation

/// The Desktop personal work view (T630): the work the signed-in person's
/// work groups show, read-only, with a chat only where one is verifiably
/// theirs. `gtk/src/models/personal_work.rs` is the Linux and Windows
/// counterpart, in the same words; both run `shared/personal-work/cases.json`.
///
/// Work groups are `session-intel-work-groups/1` as pinned (see
/// `WorkGroups.swift`). That contract binds no group or member to a person,
/// so the view is shown only when the serving side attests person scope;
/// otherwise the work stays in Topics, the workspace view. A member's chat
/// comes only from a separate binding: a session on this computer, or one
/// relay roster agent with the member's provider and session id that is the
/// signed-in person's (`is_self` with an owner hash), read for the same
/// person and workspace. Anything less keeps the session, without a chat;
/// work is never dropped or attributed to anyone else.
public enum PersonalWorkCopy {
    public static let title = "Your work"
    /// The view without an attested person scope.
    public static let unavailableScope =
        "Agent Relay can't confirm which work is yours yet. Topics in Sessions shows your workspace's work."
    /// The view when the work groups could not be read.
    public static let unavailableRead = "Your work can't be read right now."
    /// A member bound to no chat this person can open.
    public static let notOnThisComputer = "That chat isn't on this computer."
    /// A member whose chat could not be verified as this person's.
    public static let unconfirmed = "Can't confirm this chat is yours, so it isn't opened here."
}

/// Who the serving side attests a work-groups answer is scoped to. The
/// core reports none today, so the view is unavailable until it does.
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
    /// Nothing binds it to a chat here.
    case notOnThisComputer = "not_on_this_computer"
    /// A chat matched but is not verifiably this person's, or not uniquely.
    case unconfirmed
}

/// What opening a session in the view does.
public enum PersonalWorkChat: Equatable, Sendable {
    /// Opens the local session row in the reader.
    case local(row: String)
    /// Opens a relay conversation with this agent over the existing transport.
    case relay(address: String)
    /// Shows the session without a chat.
    case none(PersonalWorkNoChat)
}

/// One session under a topic, in outline order.
public struct PersonalWorkSession: Identifiable, Equatable, Sendable {
    public let depth: Int
    public let node: WorkGroupNode
    public let chat: PersonalWorkChat

    public var id: String { node.id }
}

/// One work group with every member it lists.
public struct PersonalWorkTopic: Identifiable, Equatable, Sendable {
    public let topic: WorkGroupTopic
    public let sessions: [PersonalWorkSession]

    public var id: String { topic.id }
}

/// What the view shows.
public enum PersonalWorkView: Equatable, Sendable {
    /// Nothing read for this person and workspace yet.
    case reading
    /// Read, but not attested as this person's work.
    case unavailableScope
    /// Unavailable, refused or inconsistent: nothing wider is shown.
    case unavailableRead
    case ok([PersonalWorkTopic])
}

public enum PersonalWork {
    /// The view for `identity` (`site|account|workspace`), from the work
    /// groups read for `workGroupsIdentity` with the attested `scope`, this
    /// computer's sessions, and the roster read for `rosterIdentity`.
    public static func view(answer: WorkGroupsAnswer?, scope: WorkGroupsScope?, workspace: String,
                            identity: String, workGroupsIdentity: String,
                            local: [PersonalWorkLocalSession],
                            roster: [RosterAgent], rosterIdentity: String) -> PersonalWorkView {
        // Checkpoint 1: the interface only; the cases in
        // shared/personal-work/cases.json define the behaviour.
        .reading
    }
}
