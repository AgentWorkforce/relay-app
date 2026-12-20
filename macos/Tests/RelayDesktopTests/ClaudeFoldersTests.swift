import XCTest
@testable import RelayDesktopCore

final class ClaudeFoldersTests: XCTestCase {
    private func settings(_ json: String) throws -> SettingsValues {
        try JSONDecoder().decode(SettingsValues.self, from: Data(json.utf8))
    }

    func testTheWatchedFoldersDecodeWithWhyEachIsWatched() throws {
        let values = try settings(#"{"allow_self_registration":true,"auto_activate":false,"claude_config_dirs":[{"path":"/Users/m/.claude","origin":"default","shared":false},{"path":"/Users/m/.seclaude","origin":"running","shared":true},{"path":"/opt/claude","origin":"added","shared":true}]}"#)
        let folders = try XCTUnwrap(values.claudeConfigDirs)
        XCTAssertEqual(folders.map(\.origin).map(ClaudeFolders.originLabel),
                       ["Default", "Seen on a running session", "Added here"])
        XCTAssertEqual(folders.filter(ClaudeFolders.isRemovable).map(\.path), ["/opt/claude"])
        XCTAssertEqual(folders.map(ClaudeFolders.rowDetail),
                       ["Default · Not shared", "Seen on a running session", "Added here"])
        XCTAssertEqual(ClaudeFolders.adding("/Users/m/.work", to: folders), ["/opt/claude", "/Users/m/.work"])
        XCTAssertEqual(ClaudeFolders.adding("/opt/claude", to: folders), ["/opt/claude"])
        XCTAssertEqual(ClaudeFolders.removing("/opt/claude", from: folders), [])
        let without = try settings(#"{"allow_self_registration":true,"auto_activate":false}"#)
        XCTAssertNil(without.claudeConfigDirs)
        XCTAssertNil(without.claudeCloudSessions)
    }

    func testCloudSessionsAreAnOptInSetting() throws {
        let values = try settings(#"{"allow_self_registration":true,"auto_activate":false,"claude_cloud_sessions":false}"#)
        XCTAssertEqual(values.claudeCloudSessions, false)
        let change = try JSONEncoder().encode(SettingsChange(claudeCloudSessions: true))
        XCTAssertEqual(String(decoding: change, as: UTF8.self), #"{"claude_cloud_sessions":true}"#)
    }

    func testCloudHealthNamesTheStateReasonFixAndLastSuccess() {
        let health = ClaudeCloudHealth(
            atMs: 1_800_000_060_000,
            keychainErrorCode: -25337,
            lastSuccessMs: 1_800_000_000_000,
            reason: "Agent Relay is blocked from reading Claude Code's credential (Keychain error -25337). Turn Claude Code cloud sessions off and on again in Settings, then choose Always Allow",
            state: .blocked
        )
        XCTAssertEqual(ClaudeCloudHealthCopy.label(health), "Blocked")
        let detail = ClaudeCloudHealthCopy.detail(health)
        XCTAssertTrue(detail.contains("Keychain error -25337"))
        XCTAssertTrue(detail.contains("choose Always Allow"))
        XCTAssertTrue(detail.contains("Last successful pass:"))
        XCTAssertEqual(ClaudeCloudHealthCopy.label(nil), "Checking")
        XCTAssertTrue(ClaudeCloudHealthCopy.detail(nil).contains("No successful pass"))
    }

    func testTheClaudeCodeSignInIsOfferedOnlyWhenTheCoreSaysSo() throws {
        let offered = try JSONDecoder().decode(ClaudeCloudHealth.self, from: Data(
            #"{"state":"needs_attention","reason":"Claude Code is not signed in","claude_code_sign_in":true}"#.utf8))
        XCTAssertTrue(ClaudeCloudHealthCopy.offersSignIn(offered))
        let absent = try JSONDecoder().decode(ClaudeCloudHealth.self, from: Data(#"{"state":"blocked"}"#.utf8))
        XCTAssertFalse(ClaudeCloudHealthCopy.offersSignIn(absent))
        XCTAssertFalse(ClaudeCloudHealthCopy.offersSignIn(nil))
        XCTAssertEqual(ClaudeCloudHealthCopy.signInLabel, "Sign in to Claude Code")
        XCTAssertEqual(ClaudeCloudHealthCopy.signInHelp,
                       "Opens Claude Code's sign-in (claude auth login) in a terminal window. Agent Relay resumes cloud sessions once it finishes.")
    }

    func testPathsUnderHomeAreShortened() {
        XCTAssertEqual(ClaudeFolders.displayPath("/Users/m/.seclaude", home: "/Users/m"), "~/.seclaude")
        XCTAssertEqual(ClaudeFolders.displayPath("/Users/m", home: "/Users/m"), "~")
        XCTAssertEqual(ClaudeFolders.displayPath("/Users/mo/.claude", home: "/Users/m"), "/Users/mo/.claude")
        XCTAssertEqual(ClaudeFolders.displayPath("/opt/claude", home: ""), "/opt/claude")
    }

    func testAddingAClaudeAccountIsWordedAsOnLinux() {
        XCTAssertEqual(ClaudeFolders.addAccountLabel, "Add Claude Account…")
        XCTAssertEqual(ClaudeFolders.addAccountHelp,
                       "Sign in to another Claude account. Agent Relay makes a Claude Code folder for it, shares your settings and skills with it, and puts its sessions on the relay")
        XCTAssertEqual(ClaudeFolders.accountSignInOpened("/Users/m/.claude-2", home: "/Users/m"),
                       "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in.")
        XCTAssertEqual(ClaudeFolders.accountSignInOpened("/Users/m/.claude-2", home: "/Users/m", notShared: ["skills"]),
                       "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in. Agent Relay could not share your skills with it, so this account starts without it.")
        XCTAssertEqual(ClaudeFolders.accountSignInOpened("/Users/m/.claude-2", home: "/Users/m",
                                                         notShared: ["skills", "commands", "agents"]),
                       "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in. Agent Relay could not share your skills, commands and agents with it, so this account starts without them.")
    }

    func testWordingMatchesLinux() {
        XCTAssertEqual(ClaudeFolders.title, "Claude Code folders")
        XCTAssertEqual(ClaudeFolders.detail,
                       "Agent Relay finds Claude Code sessions and uploads their transcripts from each shared folder. A folder a running session uses through CLAUDE_CONFIG_DIR is added when it is seen. Turn a folder off to keep its sessions off the relay and out of uploads.")
        XCTAssertEqual(ClaudeFolders.cloudTitle, "Claude Code cloud sessions")
        XCTAssertTrue(ClaudeFolders.cloudDetail.hasPrefix(
            "Also upload your claude.ai cloud sessions, read with the Claude Code login in ~/.claude while that folder is shared. "))
        XCTAssertEqual(ClaudeFolders.originLabel("sibling"), "Another Claude login")
        XCTAssertEqual(ClaudeFolders.originLabel("environment"), "Set by AGENT_RELAY_CLAUDE_CONFIG_DIRS")
    }
}
