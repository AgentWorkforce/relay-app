import Foundation

/// Each account's subscription usage (`accounts.usage`), in Settings ›
/// Providers › Claude Code and Codex. The Linux app's
/// `models::settings::account_usage_*` matches this word for word.
public enum AccountUsageCopy {
    public static let sectionTitle = "Usage"
    public static let detail = "How much of each account's plan is used, read with that account's own sign-in."
    public static let refreshLabel = "Refresh"
    public static let reading = "Reading usage…"
    public static let signedOut = "Not signed in"
    public static let needsKeychainAccess = "Turn on Claude Code cloud sessions under Sharing to let Agent Relay read this account's usage with its sign-in in your Keychain"
    public static let unavailable = "Usage could not be read"

    /// The accounts of `provider` (`claude`, `codex`), in the core's order.
    public static func accounts(_ usage: AccountsUsage?, provider: String) -> [AccountUsage] {
        (usage?.accounts ?? []).filter { $0.provider == provider }
    }

    /// One account's line: its plan and each window, or why there is none.
    public static func line(_ account: AccountUsage, nowMs: Int64) -> String {
        switch account.state {
        case .signedOut: return signedOut
        case .needsKeychainAccess: return needsKeychainAccess
        case .unavailable: return unavailable
        case .read:
            var parts: [String] = []
            if let plan = account.plan, !plan.isEmpty { parts.append(plan.prefix(1).uppercased() + plan.dropFirst()) }
            parts.append(contentsOf: account.windows.map { window($0, nowMs: nowMs) })
            return parts.joined(separator: " · ")
        }
    }

    /// `5-hour 34%, resets in 3 h`.
    public static func window(_ window: AccountUsageWindow, nowMs: Int64) -> String {
        var text = "\(windowName(window.window)) \(Int(window.usedPercent.rounded()))%"
        if let resets = window.resetsAtMs, let wait = resetsIn(resets - nowMs) {
            text += ", resets in \(wait)"
        }
        return text
    }

    public static func windowName(_ id: String) -> String {
        switch id {
        case "five_hour": return "5-hour"
        case "weekly": return "Weekly"
        case "limit": return "Limit"
        default:
            if id.hasPrefix("weekly_") {
                let model = id.dropFirst("weekly_".count)
                return "Weekly " + model.prefix(1).uppercased() + model.dropFirst()
            }
            if id.hasSuffix("_minutes"), let minutes = Int(id.dropLast("_minutes".count)) {
                return "\(minutes)-minute"
            }
            return id
        }
    }

    /// `12 min`, `3 h` or `5 d`; nil once passed.
    static func resetsIn(_ milliseconds: Int64) -> String? {
        guard milliseconds > 0 else { return nil }
        let minutes = (milliseconds + 59_999) / 60_000
        if minutes < 60 { return "\(minutes) min" }
        if minutes < 48 * 60 { return "\((minutes + 59) / 60) h" }
        return "\((minutes + 1439) / 1440) d"
    }
}
