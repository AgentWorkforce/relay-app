import RelayDesktopCore
import XCTest

final class ProviderAccountsTests: XCTestCase {
    func testOnlyProvidersWithALoginFolderAreOffered() {
        for id in ["grok", "copilot", "pi"] { XCTAssertTrue(ProviderAccounts.isSupported(id), id) }
        for id in ["cursor", "muse", "antigravity", "opencode", "devin", "droid"] {
            XCTAssertFalse(ProviderAccounts.isSupported(id), id)
        }
    }

    func testAddingAProviderAccountIsWordedAsOnLinux() {
        XCTAssertEqual(ProviderAccounts.sectionTitle, "Accounts")
        XCTAssertEqual(ProviderAccounts.title("grok"), "Grok accounts")
        XCTAssertEqual(ProviderAccounts.detail("grok"),
                       "Sign in to another Grok account. Agent Relay makes a Grok folder for it (GROK_HOME) and shares your config.toml, AGENTS.md, hooks, plugins and skills with it. Each account keeps its own login.")
        XCTAssertEqual(ProviderAccounts.detail("copilot"),
                       "Sign in to another Copilot CLI account. Agent Relay makes a Copilot CLI folder for it (COPILOT_HOME) and shares your settings, MCP servers, instructions, hooks, skills, agents and extensions with it. Each account keeps its own login.")
        XCTAssertEqual(ProviderAccounts.detail("pi"),
                       "Sign in to another Pi account. Agent Relay makes a Pi folder for it (PI_CODING_AGENT_DIR) and shares your settings, AGENTS.md, MCP servers, extensions, skills, prompts and themes with it. Each account keeps its own login.")
        XCTAssertEqual(ProviderAccounts.addLabel("pi"), "Add Pi Account…")
        XCTAssertEqual(ProviderAccounts.addHelp("copilot"), "Sign in to another Copilot CLI account in a Copilot CLI folder of its own")
        XCTAssertEqual(ProviderAccounts.signInOpened("grok", run: "GROK_HOME=/Users/m/.grok-2 grok"),
                       "Finish signing in to Grok in the window that opened. Then run GROK_HOME=/Users/m/.grok-2 grok to use this account.")
    }
}
