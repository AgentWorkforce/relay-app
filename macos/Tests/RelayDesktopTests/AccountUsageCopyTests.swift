import RelayDesktopCore
import XCTest

final class AccountUsageCopyTests: XCTestCase {
    private let now: Int64 = 1_800_000_000_000

    func testAReadAccountShowsItsPlanAndEachWindowAsOnLinux() {
        let account = AccountUsage(
            path: "/Users/m/.claude-2", plan: "max", provider: "claude", state: .read,
            windows: [
                AccountUsageWindow(resetsAtMs: now + 3 * 3_600_000, usedPercent: 34.4, window: "five_hour", windowMinutes: 300),
                AccountUsageWindow(resetsAtMs: now + 5 * 86_400_000, usedPercent: 12, window: "weekly", windowMinutes: 10080),
                AccountUsageWindow(resetsAtMs: now - 1, usedPercent: 99.6, window: "weekly_opus"),
            ])
        XCTAssertEqual(AccountUsageCopy.line(account, nowMs: now),
                       "Max · 5-hour 34%, resets in 3 h · Weekly 12%, resets in 5 d · Weekly Opus 100%")
    }

    func testOtherStatesAndNamesAreWordedAsOnLinux() {
        XCTAssertEqual(AccountUsageCopy.sectionTitle, "Usage")
        XCTAssertEqual(AccountUsageCopy.detail, "How much of each account's plan is used, read with that account's own sign-in.")
        let signedOut = AccountUsage(path: "/p", provider: "codex", state: .signedOut)
        XCTAssertEqual(AccountUsageCopy.line(signedOut, nowMs: now), "Not signed in")
        XCTAssertEqual(AccountUsageCopy.line(AccountUsage(path: "/p", provider: "claude", state: .needsKeychainAccess), nowMs: now),
                       "Turn on Claude Code cloud sessions under Sharing to let Agent Relay read this account's usage with its sign-in in your Keychain")
        XCTAssertEqual(AccountUsageCopy.line(AccountUsage(path: "/p", provider: "codex", state: .unavailable), nowMs: now), "Usage could not be read")
        XCTAssertEqual(AccountUsageCopy.windowName("90_minutes"), "90-minute")
        XCTAssertEqual(AccountUsageCopy.window(AccountUsageWindow(resetsAtMs: now + 12 * 60_000, usedPercent: 5, window: "limit"), nowMs: now),
                       "Limit 5%, resets in 12 min")
        let usage = AccountsUsage(accounts: [signedOut, AccountUsage(path: "/q", provider: "claude", state: .read)])
        XCTAssertEqual(AccountUsageCopy.accounts(usage, provider: "codex").map(\.path), ["/p"])
    }
}
