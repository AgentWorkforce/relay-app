import Foundation

/// Another Codex account (`codex_account.add`), in Settings › Providers ›
/// Codex: a new `.codex-<n>` home and Codex's own sign-in for it. The Linux
/// app's `models::settings::CODEX_ACCOUNT_*` matches this word for word.
public enum CodexAccounts {
    public static let sectionTitle = "Accounts"
    public static let title = "Codex accounts"
    public static let detail = "Sign in to another Codex account. Agent Relay makes a Codex home for it (CODEX_HOME), shares your AGENTS.md, prompts and skills with it and starts it with your config.toml. Each account keeps its own login."
    public static let addLabel = "Add Codex Account…"
    public static let addHelp = "Sign in to another Codex account in a Codex home of its own"
    /// The line shown once the account's sign-in opens.
    public static func signInOpened(_ path: String, home: String) -> String {
        "Finish signing in to Codex in the window that opened. Agent Relay uses \(ClaudeFolders.displayPath(path, home: home)) for this account once you have signed in."
    }
    /// The line under the section for the home added at `path`: the sign-in
    /// until `settings` lists the home (once it holds a login), then that it
    /// was added.
    public static func note(_ path: String, settings: SettingsValues?, home: String) -> String {
        AddedAccounts.isListed(path, in: settings)
            ? AddedAccounts.added(path, home: home) : signInOpened(path, home: home)
    }
}
