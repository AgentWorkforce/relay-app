import Foundation

/// The "shared with <group>" chips in an uploaded session's details
/// (`sessions.access_groups.*`). Linux words them the same
/// (`gtk/src/models/session_access_groups.rs`).
public enum SessionAccessGroups {
    /// A chip's text: the group's id, as the server names it. A tombstoned
    /// group is still on the session's access list and reads the same.
    public static func chip(_ groupID: String) -> String { "shared with \(groupID)" }

    /// The chip's remove button, as read aloud and on hover.
    public static func removeLabel(_ groupID: String) -> String { "Remove \(chip(groupID))" }

    /// Shown when the core could not be asked to remove a group at all.
    public static let removeFailed = "Couldn't remove that group. Try again."

    /// Whether Cloud knows the session, so it can have groups: only an
    /// uploaded session does; a local-only one shows no chips.
    public static func shows(_ upload: UploadSession?) -> Bool { upload?.status == .uploaded }

    /// The group ids to show after `answer`, or nil to keep the chips shown.
    /// A list that is not available shows none; a failed answer (a remove
    /// that failed, or groups still being updated) keeps what was shown.
    public static func after(_ answer: SessionAccessGroupsAnswer, removing: Bool) -> [String]? {
        switch answer.outcome {
        case .ok: answer.groups.map(\.groupId)
        case .failed: nil
        case .unavailable: removing ? nil : []
        }
    }
}
