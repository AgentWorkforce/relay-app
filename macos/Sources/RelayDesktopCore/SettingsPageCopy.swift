import Foundation

/// The words of Settings' Sharing & privacy, Account and Diagnostics pages,
/// laid out as the design draws them. GTK's `models::settings_pages` says
/// the same, with "this computer" where the Mac says "this Mac".

/// The collapsed "More" row at the bottom of a page.
public enum SettingsMoreCopy {
    public static let title = "More"
}

/// Sharing & privacy › Upload sessions.
public enum UploadSessionsCopy {
    public static let section = "Upload sessions"
    /// A core where joining the relay can also upload a session.
    public static let descriptionLegacy = "Uploaded sessions can be read by your workspace. Sessions on the relay always upload."
    /// A core where putting a session on the relay never uploads it.
    public static let descriptionIndependent = "Uploaded sessions can be read by your workspace. Putting a session on the relay doesn't upload it."

    public static func description(independent: Bool) -> String {
        independent ? descriptionIndependent : descriptionLegacy
    }

    /// The explainer and upload progress, under More.
    public static let detailsSection = "How uploads work"
    public static let uploadDetails = "Upload details"
}

public extension SharingMode {
    /// The mode's row title in Settings.
    var rowTitle: String {
        switch self {
        case .selected: return "Only sessions I choose"
        case .new: return "New sessions"
        case .all: return "All sessions, old and new"
        }
    }

    /// The mode's note under its row in Settings.
    var rowNote: String {
        switch self {
        case .selected: return "New sessions stay on this Mac until you turn on Upload for them."
        case .new: return "Every new session uploads. Older ones stay on this Mac."
        case .all: return "Sessions you turned off stay off."
        }
    }
}

/// Sharing & privacy › Reports: the analytics switch.
public enum ReportsCopy {
    public static let section = "Reports"
    public static let title = "Share usage and error reports"
    public static let detail = "Which features you use and kinds of errors – never message text, paths or credentials."
    /// The row's help: what the design keeps behind "How it works".
    public static let more = "Linked to your Agent Relay account after sign-in. Searches, URLs and raw errors are never sent. Turning this off stops all of it."
}

/// Account's Workspace section.
public enum AccountPageCopy {
    public static let workspaceSection = "Workspace"
    public static let workspaceNote = "Shared sessions belong here. To switch, log out and sign in to another workspace."
    public static let healthNote = "Your sign-in and workspace access are checked automatically."
    public static let checkNow = "Check now"
    public static let checking = "Checking…"
    public static let logOutNote = "Logging out stops uploads and disconnects this app. Local sessions stay where they are."
}

/// Diagnostics' report row and request list.
public enum DiagnosticsPageCopy {
    public static let reportTitle = "Copy a report for support"
    public static let reportNote = "App version, connection and workspace details – no message text."
    public static let copyReport = "Copy report"
    public static let copied = "Copied"
    public static let requests = "Recent requests"
    public static let failuresOnly = "Failures only"
}
