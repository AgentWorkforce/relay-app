import Foundation

/// Shared wording and presentation rules for session directory groups.
public enum SessionAccessGroups {
    public static func name(_ group: SessionAccessGroup, directory: [SessionAccessGroup] = []) -> String {
        let names = [group.displayName, directory.first { $0.groupId == group.groupId }?.displayName]
        let label = names.compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty } ?? group.groupId
        return group.state == "tombstoned" ? label + " (retired)" : label
    }

    public static func chip(_ group: SessionAccessGroup, directory: [SessionAccessGroup] = []) -> String {
        chip(name(group, directory: directory))
    }
    public static func chip(_ name: String) -> String { "shared with \(name)" }
    public static func removeLabel(_ name: String) -> String { "Remove \(chip(name))" }
    public static let removeFailed = "Couldn't remove that group. Try again."
    public static let addFailed = "Couldn't add that group. Try again."
    public static let directoryFailed = "Couldn't load groups to add. Try again."
    public static let retry = "Retry"

    /// Why the picker's directory is missing after an outage (shown with
    /// Retry), or nil: it was read, or it was refused (403/404), which hides
    /// the picker silently.
    public static func directoryFailure(_ answer: SessionAccessGroupsAnswer?) -> String? {
        guard let answer else { return directoryFailed }
        return answer.outcome == .failed ? (answer.message ?? directoryFailed) : nil
    }

    public static func shows(_ upload: UploadSession?) -> Bool { upload?.status == .uploaded }

    /// Exclude existing grants and inactive directory groups. Sort by name;
    /// the UUID makes ordering stable when names are the same.
    public static func available(_ directory: [SessionAccessGroup], shared: [SessionAccessGroup]) -> [SessionAccessGroup] {
        directory.filter { group in
            group.state == "active" && !shared.contains { $0.groupId == group.groupId }
        }.sorted {
            let compared = name($0).localizedCaseInsensitiveCompare(name($1))
            return compared == .orderedSame ? $0.groupId < $1.groupId : compared == .orderedAscending
        }
    }

    public static func pickerLabel(_ group: SessionAccessGroup, directory: [SessionAccessGroup]) -> String {
        let label = name(group)
        return directory.filter { name($0) == label }.count > 1 ? "\(label) (\(group.groupId))" : label
    }

    /// nil keeps the current chips after a failed or uncertain change.
    public static func after(_ answer: SessionAccessGroupsAnswer, removing: Bool) -> [SessionAccessGroup]? {
        switch answer.outcome {
        case .ok: answer.groups
        case .failed: nil
        case .unavailable: removing ? nil : []
        }
    }
}
