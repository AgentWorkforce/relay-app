import Foundation

/// Another account for a provider whose login lives in a folder one
/// variable moves (`provider_account.add`), in Settings › Providers: Grok,
/// Copilot CLI and Pi. The Linux app's `models::settings::provider_account_*`
/// matches this word for word.
public enum ProviderAccounts {
    struct Provider {
        let name: String
        let variable: String
        let shares: String
    }

    static let providers: [String: Provider] = [
        "grok": Provider(name: "Grok", variable: "GROK_HOME",
                         shares: "config.toml, AGENTS.md, hooks, plugins and skills"),
        "copilot": Provider(name: "Copilot CLI", variable: "COPILOT_HOME",
                            shares: "settings, MCP servers, instructions, hooks, skills, agents and extensions"),
        "pi": Provider(name: "Pi", variable: "PI_CODING_AGENT_DIR",
                       shares: "settings, AGENTS.md, MCP servers, extensions, skills, prompts and themes"),
    ]

    /// Whether Settings offers another account for `id`.
    public static func isSupported(_ id: String) -> Bool { providers[id] != nil }

    public static let sectionTitle = "Accounts"

    public static func title(_ id: String) -> String { "\(name(id)) accounts" }

    public static func detail(_ id: String) -> String {
        guard let provider = providers[id] else { return "" }
        return "Sign in to another \(provider.name) account. Agent Relay makes a \(provider.name) folder for it (\(provider.variable)) and shares your \(provider.shares) with it. Each account keeps its own login."
    }

    public static func addLabel(_ id: String) -> String { "Add \(name(id)) Account…" }

    public static func addHelp(_ id: String) -> String {
        "Sign in to another \(name(id)) account in a \(name(id)) folder of its own"
    }

    /// The line shown once the account's sign-in opens: `run` is the
    /// command that uses it, as the core worded it.
    public static func signInOpened(_ id: String, run: String) -> String {
        "Finish signing in to \(name(id)) in the window that opened. Then run \(run) to use this account."
    }

    private static func name(_ id: String) -> String { providers[id]?.name ?? id }
}
