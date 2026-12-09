import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class ProviderPreparationTests: XCTestCase {
    private func preparing() -> ToolIntegration {
        ToolIntegration(canInstall: false, canRepair: false, canUninstall: true,
                        detail: "You’re signed in. Agent Relay is preparing your local sessions.",
                        detected: true, id: "codex", name: "Codex", selected: true,
                        state: "preparing", statusLabel: "Preparing sessions", supported: true)
    }

    func testPreparationDoesNotAskForSignInOrSetup() {
        let tool = preparing()
        let healthStates: [String?] = [nil, "ready"]
        for health in healthStates {
            let shown = ProviderConnectionPresentation(tool, health: health)
            XCTAssertEqual(shown.status, "Preparing sessions")
            XCTAssertEqual(shown.summary, tool.detail)
            XCTAssertNil(shown.action)
            XCTAssertNil(shown.actionTitle)
        }
    }

    func testPreparationDoesNotHideActualAccountFailures() {
        let tool = preparing()
        let shown = ProviderConnectionPresentation(tool, health: "sign_in_required")
        XCTAssertEqual(shown.status, "Sign in required")
        XCTAssertEqual(shown.action, .account)
        XCTAssertEqual(ProviderConnectionPresentation(tool, health: "offline").action, .check)
    }

    /// Antigravity has no MCP setup (supported is false), yet its hooks are
    /// its setup: the header is the core's status, never "Setup not
    /// available yet", for each row the core sends. GTK:
    /// `antigravity_header_is_the_cores_status`.
    func testAntigravityHeaderIsTheCoresStatus() {
        let rows: [(selected: Bool, state: String, label: String, detail: String)] = [
            (true, "configured", "Hooks connected", "Agent Relay's hooks can deliver messages. Relay MCP setup is shown in Connection details. In a new Antigravity chat, say ‘go on the relay’ to join; open Sessions, select that chat, then choose Details to check Receive messages."),
            (true, "action_required", "Messaging off", "Agent Relay's Antigravity hooks are off, so messages to Antigravity conversations wait unheard."),
            (false, "action_required", "Action needed", "Antigravity has never run on this computer. Open Antigravity once, then add it again."),
        ]
        for row in rows {
            let tool = ToolIntegration(canInstall: false, canRepair: false, canUninstall: false,
                                       detail: row.detail, detected: true, id: "antigravity", name: "Antigravity",
                                       selected: row.selected, state: row.state, statusLabel: row.label, supported: false)
            let shown = ProviderConnectionPresentation(tool, health: "ready")
            XCTAssertEqual(shown.status, row.label)
            XCTAssertEqual(shown.summary, row.detail)
            XCTAssertNil(shown.action, row.label)
        }
    }
}
