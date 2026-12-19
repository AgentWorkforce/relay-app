import RelayDesktopCore
import XCTest

final class CodexAccountsTests: XCTestCase {
    func testAddingACodexAccountIsWordedAsOnLinux() {
        XCTAssertEqual(CodexAccounts.sectionTitle, "Accounts")
        XCTAssertEqual(CodexAccounts.title, "Codex accounts")
        XCTAssertEqual(CodexAccounts.detail,
                       "Sign in to another Codex account. Agent Relay makes a Codex home for it (CODEX_HOME), shares your AGENTS.md, prompts and skills with it and starts it with your config.toml. Each account keeps its own login.")
        XCTAssertEqual(CodexAccounts.addLabel, "Add Codex Account…")
        XCTAssertEqual(CodexAccounts.addHelp, "Sign in to another Codex account in a Codex home of its own")
        XCTAssertEqual(CodexAccounts.signInOpened("/Users/m/.codex-2", home: "/Users/m"),
                       "Finish signing in to Codex in the window that opened. Agent Relay uses ~/.codex-2 for this account once you have signed in.")
    }
}
