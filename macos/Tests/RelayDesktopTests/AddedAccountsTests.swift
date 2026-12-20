import RelayDesktopCore
import XCTest

final class AddedAccountsTests: XCTestCase {
    private func settings(_ json: String) throws -> SettingsValues {
        try JSONDecoder().decode(SettingsValues.self, from: Data(json.utf8))
    }

    func testTheSignInNoteTurnsIntoAddedOnceTheCoreListsTheFolder() throws {
        let before = try settings(#"{"allow_self_registration":true,"auto_activate":false,"claude_config_dirs":[{"path":"/Users/m/.claude","origin":"default","shared":true},{"path":"/Users/m/.claude-test","origin":"sibling","shared":true}]}"#)
        XCTAssertEqual(ClaudeFolders.accountNote("/Users/m/.claude-2", settings: before, home: "/Users/m"),
                       "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in.")
        let after = try settings(#"{"allow_self_registration":true,"auto_activate":false,"claude_config_dirs":[{"path":"/Users/m/.claude","origin":"default","shared":true},{"path":"/Users/m/.claude-2/","origin":"sibling","shared":true}]}"#)
        XCTAssertEqual(ClaudeFolders.accountNote("/Users/m/.claude-2", settings: after, home: "/Users/m"),
                       "Added ~/.claude-2 for this account.")
        XCTAssertEqual(AddedAccounts.appeared(["/Users/m/.claude-2", "/Users/m/.codex-2"], in: after), ["/Users/m/.claude-2"])
        XCTAssertFalse(AddedAccounts.isListed("/Users/m/.claude-2", in: nil))
    }

    func testACodexHomeIsAddedOnceTheCoreListsIt() throws {
        let home = #"{"path":"/Users/m/.codex-2","origin":"sibling","shared":true}"#
        let listed = try settings(#"{"allow_self_registration":true,"auto_activate":false,"codex_homes":["# + home + "]}")
        XCTAssertEqual(CodexAccounts.note("/Users/m/.codex-2", settings: listed, home: "/Users/m"),
                       "Added ~/.codex-2 for this account.")
        XCTAssertEqual(CodexAccounts.note("/Users/m/.codex-3", settings: listed, home: "/Users/m"),
                       "Finish signing in to Codex in the window that opened. Agent Relay uses ~/.codex-3 for this account once you have signed in.")
    }

    func testAnAccountIsTitledWithItsEmailThenItsFolder() throws {
        XCTAssertEqual(AccountTitle.title(path: "/Users/m/.claude-2", email: "person@example.com", home: "/Users/m"),
                       "person@example.com · ~/.claude-2")
        XCTAssertEqual(AccountTitle.title(path: "/Users/m/.claude-2", email: nil, home: "/Users/m"), "~/.claude-2")
        XCTAssertEqual(AccountTitle.title(path: "/Users/m/.claude-2", email: " ", home: "/Users/m"), "~/.claude-2")
        let usage = try JSONDecoder().decode(AccountsUsage.self, from: Data(#"""
        {"accounts":[{"provider":"claude","path":"/Users/m/.claude-2/","email":"person@example.com","state":"read"},
                     {"provider":"codex","path":"/Users/m/.codex","state":"signed_out"}]}
        """#.utf8))
        XCTAssertEqual(usage.accounts[0].email, "person@example.com")
        XCTAssertNil(usage.accounts[1].email)
        XCTAssertEqual(AccountTitle.emails(usage), ["/Users/m/.claude-2": "person@example.com"])
    }
}
