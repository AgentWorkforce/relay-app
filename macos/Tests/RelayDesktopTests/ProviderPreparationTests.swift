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
    /// available yet". GTK: `antigravity_header_is_the_cores_status`.
    func testAntigravityHeaderIsTheCoresStatus() {
        let detail = "Agent Relay's hooks are in Antigravity's ~/.gemini/config/hooks.json."
        let tool = ToolIntegration(canInstall: false, canRepair: false, canUninstall: false,
                                   detail: detail, detected: true, id: "antigravity", name: "Antigravity",
                                   selected: true, state: "configured", statusLabel: "Connected", supported: false)
        let shown = ProviderConnectionPresentation(tool, health: "ready")
        XCTAssertEqual(shown.status, "Connected")
        XCTAssertEqual(shown.summary, detail)
        XCTAssertNil(shown.action)
    }
}