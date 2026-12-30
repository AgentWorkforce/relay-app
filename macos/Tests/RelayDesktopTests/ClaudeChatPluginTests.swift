import XCTest
@testable import RelayDesktopCore

final class ClaudeChatPluginTests: XCTestCase {
    func testChoosesOnlyTheExactProductionSite() {
        for site in ["https://agentrelay.com", "https://agentrelay.com/", " https://agentrelay.com/cloud/ "] {
            XCTAssertEqual(ClaudeChatPlugin.forSite(site), .cloud, site)
        }
        for site in ["https://app.agentrelay.com", "https://api.public.agentrelay.com/cloud"] {
            XCTAssertEqual(ClaudeChatPlugin.forSite(site), .aws, site)
        }
        for site in ["", "http://agentrelay.com", "https://staging.agentrelay.com", "https://www.agentrelay.com",
                     "https://agentrelay.com.example.com", "https://agentrelay.com:8443", "https://agentrelay.com/other",
                     "https://user@agentrelay.com", "https://agentrelay.com?x=1", "http://localhost:8787",
                     "https://relay.example.com"] {
            XCTAssertNil(ClaudeChatPlugin.forSite(site), site)
        }
        XCTAssertEqual(ClaudeChatPlugin.cloud.name, "agent-relay-sessions")
        XCTAssertEqual(ClaudeChatPlugin.aws.name, "agent-relay-sessions-aws")
        XCTAssertEqual(ClaudeChatPlugin.pluginsURL.absoluteString, "https://claude.ai/customize/plugins")
    }

    /// Word for word the core's `mcp_settings::claude_plugin`, which GTK shows.
    func testWordingMatchesTheCore() {
        XCTAssertEqual(ClaudeChatPlugin.aws.steps, [
            "In Claude, choose “Agent Relay — AWS production”, then Connect.",
            "Choose Add marketplace and paste the setup address.",
            "Turn on Sync automatically and add “Agent Relay — AWS production”.",
            "Select Connect and sign in to Agent Relay AWS production (app.agentrelay.com) with the account you use here.",
        ])
        XCTAssertEqual(ClaudeChatPlugin.cloud.steps[2], "Turn on Sync automatically and add “Agent Relay”.")
        XCTAssertEqual(ClaudeChatPlugin.heading, "Connect Claude")
        XCTAssertEqual(ClaudeChatPlugin.action, "Continue in Claude")
        XCTAssertEqual(ClaudeChatPlugin.unavailable,
                       "This Agent Relay site does not have a Claude plugin yet.")
    }

    func testHandoffShowsOnlyForAChosenSignedInClaudeChat() {
        XCTAssertTrue(ClaudeChatPlugin.handoffShown(id: "claude-chat", selected: true, state: "installed"))
        XCTAssertFalse(ClaudeChatPlugin.handoffShown(id: "claude-chat", selected: true, state: "signed_out"))
        XCTAssertFalse(ClaudeChatPlugin.handoffShown(id: "claude-chat", selected: false, state: "installed"))
        XCTAssertFalse(ClaudeChatPlugin.handoffShown(id: "claude", selected: true, state: "installed"))
    }
}
