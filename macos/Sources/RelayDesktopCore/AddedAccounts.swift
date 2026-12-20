import Foundation

/// A Claude Code folder or Codex home added in Settings (`claude_account.add`,
/// `codex_account.add`) until the core lists it in `claude_config_dirs` or
/// `codex_homes`. The core finds such a folder on its own, without telling
/// the app its settings changed, so the app reads them again until it shows.
/// The Linux app's `models::accounts::added_account_*` matches this.
public enum AddedAccounts {
    /// How often settings are read again while an added account is awaited.
    public static let pollInterval: TimeInterval = 3
    /// How long an added account is awaited; a sign-in left open longer is
    /// found when Settings or the app comes to the front again.
    public static let watchLimit: TimeInterval = 600

    /// The line once the account is listed.
    public static func added(_ path: String, home: String) -> String {
        "Added \(ClaudeFolders.displayPath(path, home: home)) for this account."
    }

    /// `path` as listings are compared: no trailing slash, `.` and `..`
    /// resolved.
    public static func normalized(_ path: String) -> String {
        let standard = (path as NSString).standardizingPath
        return standard.isEmpty ? path : standard
    }

    /// Every Claude Code folder and Codex home `settings` lists.
    public static func listed(_ settings: SettingsValues?) -> Set<String> {
        let claude = settings?.claudeConfigDirs?.map(\.path) ?? []
        let codex = settings?.codexHomes?.map(\.path) ?? []
        return Set((claude + codex).map(normalized))
    }

    public static func isListed(_ path: String, in settings: SettingsValues?) -> Bool {
        listed(settings).contains(normalized(path))
    }

    /// The paths in `awaited` that `settings` now lists.
    public static func appeared(_ awaited: Set<String>, in settings: SettingsValues?) -> Set<String> {
        let shown = listed(settings)
        return awaited.filter { shown.contains(normalized($0)) }
    }
}

/// How an account's row is titled in Settings: the email it is signed in
/// with, then its folder; just the folder when there is no email (not signed
/// in, or an API key). The Linux app's `models::accounts::account_title`
/// matches this.
public enum AccountTitle {
    public static func title(path: String, email: String?, home: String) -> String {
        let folder = ClaudeFolders.displayPath(path, home: home)
        guard let email = email?.trimmingCharacters(in: .whitespaces), !email.isEmpty else { return folder }
        return "\(email) · \(folder)"
    }

    /// Each account's email by its normalized path, from `accounts.usage`.
    public static func emails(_ usage: AccountsUsage?) -> [String: String] {
        var found: [String: String] = [:]
        for account in usage?.accounts ?? [] {
            if let email = account.email, !email.isEmpty { found[AddedAccounts.normalized(account.path)] = email }
        }
        return found
    }
}
