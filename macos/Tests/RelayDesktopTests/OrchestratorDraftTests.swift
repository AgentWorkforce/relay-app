import XCTest
@testable import RelayDesktopCore

final class OrchestratorDraftTests: XCTestCase {
    func testQualifiedScopeSurvivesRejectedOrUnconfirmedSendRestoration() {
        let scopes = [OrchestratorScope(kind: "Session", title: "Review \"export\" 🌍", reference: "codex:abc:def")]
        let wire = OrchestratorDraft.message("What changed?", scopes: scopes)
        let restored = OrchestratorDraft.parse(wire)
        XCTAssertEqual(restored.text, "What changed?")
        XCTAssertEqual(restored.scopes, scopes)
        XCTAssertEqual(OrchestratorDraft.visible(wire), "Session · Review \"export\" 🌍\n\nWhat changed?")
    }
    func testMalformedOrOrdinaryMessagesRemainVerbatim() {
        for text in ["Hello", "[Agent Relay context]\nbad\n[/Agent Relay context]\n\nkeep"] {
            XCTAssertEqual(OrchestratorDraft.parse(text).text, text)
            XCTAssertTrue(OrchestratorDraft.parse(text).scopes.isEmpty)
            XCTAssertEqual(OrchestratorDraft.visible(text), text)
        }
    }
}
