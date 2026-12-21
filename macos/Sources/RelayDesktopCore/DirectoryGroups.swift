import Foundation

/// Wording and rules for Settings › Account › Groups (`directory_groups.*`).
/// GTK uses the same words (`gtk/src/models/directory_groups.rs`).
public enum DirectoryGroups {
    public static let title = "Groups"
    public static let description = "Members can read sessions shared with their group. Share a session with a group from its details. Removing a member ends access through that group."
    /// Shown in the view, always. Tags never grant access.
    public static let policy = [
        "Only the core group sees all sessions.",
        "New members start private.",
        "Tags grant no access.",
    ]
    public static let readOnly = "Only workspace admins can change groups."
    public static let loading = "Loading groups…"
    public static let empty = "No directory groups yet."
    public static let loadFailed = "Couldn't load groups. Try again."
    public static let membersFailed = "Couldn't load members. Try again."
    /// Shown, with the group's count kept, when this person may not read a
    /// group's members.
    public static let membersAdminOnly = "Only workspace admins can see this group's members."
    public static let unavailable = "Groups aren't available for this workspace."
    public static let newName = "New group name"
    public static let create = "Create group"
    public static let groupName = "Group name"
    public static let rename = "Rename"
    public static let retire = "Retire group…"
    public static let confirmRetire = "Retire group"
    public static let cancel = "Cancel"
    public static let membersLoading = "Loading members…"
    public static let noMembers = "No members yet."
    public static let chooseMember = "Choose a member"
    public static let addMember = "Add member"
    public static let remove = "Remove"
    public static let retry = "Retry"
    public static let nameLimit = 80

    public static func name(_ group: DirectoryGroup) -> String {
        let label = group.displayName?.trimmingCharacters(in: .whitespacesAndNewlines)
        return label.flatMap { $0.isEmpty ? nil : $0 } ?? group.groupId
    }

    /// The row's title. Control lists active groups only, so a retired
    /// group is no longer listed here.
    public static func label(_ group: DirectoryGroup) -> String { name(group) }

    public static func count(_ group: DirectoryGroup) -> String {
        guard let count = group.memberCount else { return "" }
        return count == 1 ? "1 member" : "\(count) members"
    }

    public static func retireQuestion(_ group: DirectoryGroup) -> String {
        "Retire \(name(group))? Members will lose access through this group."
    }

    public static func removeLabel(_ member: DirectoryGroupMember) -> String {
        "Remove \(member.name) from group"
    }

    /// The name to send, or nil while it is not 1 to 80 characters.
    public static func validName(_ text: String) -> String? {
        let name = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name.count <= nameLimit,
              !name.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { return nil }
        return name
    }

    /// Whether Rename applies: a valid name that differs from the current one.
    public static func canRename(_ text: String, group: DirectoryGroup) -> Bool {
        guard let name = validName(text) else { return false }
        return name != group.displayName
    }

    /// Whether the group's members may be read by admins only: the count
    /// shown is kept (it is not known to be zero) and no retry is offered.
    public static func membersHidden(_ answer: DirectoryGroupMembersAnswer) -> Bool {
        answer.outcome == .adminOnly && answer.members == nil
    }

    /// Whether the controls that change groups are shown.
    public static func editable(_ answer: DirectoryGroupsAnswer?) -> Bool {
        guard let answer else { return false }
        return answer.canManage && answer.outcome != .adminOnly && answer.outcome != .unavailable
    }

    /// The line shown above the groups after `answer`, if any.
    public static func notice(_ answer: DirectoryGroupsAnswer) -> String? {
        switch answer.outcome {
        case .unavailable: answer.message ?? unavailable
        default: answer.message
        }
    }
}
