import XCTest
@testable import RelayDesktopCore

final class CommandMenuTests: XCTestCase {
    private let sessions = [
        CommandMenuSession(id: "a", title: "Fix login", hint: "@api-work", source: "codex"),
        CommandMenuSession(id: "b", title: "Docs", hint: "", source: "claude"),
    ]

    func testAnEmptyQueryListsGoToAndSessions() {
        let groups = CommandMenu.groups(query: "", sessions: sessions, orchestrator: true)
        XCTAssertEqual(groups.map(\.title), ["Go to", "Actions", "Sessions"])
        XCTAssertEqual(groups[1].items, [.newSession])
        XCTAssertEqual(groups[0].items, [.orchestrator, .inbox, .sessions])
        XCTAssertEqual(groups[2].items.map(\.label), ["Fix login", "Docs"])
        XCTAssertEqual(CommandMenu.groups(query: "", sessions: [], orchestrator: false)[0].items, [.inbox, .sessions],
                       "no Orchestrator while it is off")
    }

    func testAQueryMatchesTitlesAndAgents() {
        XCTAssertEqual(CommandMenu.groups(query: "API", sessions: sessions, orchestrator: true).flatMap(\.items).map(\.label),
                       ["Fix login"])
        XCTAssertEqual(CommandMenu.groups(query: "inb", sessions: sessions, orchestrator: true).flatMap(\.items), [.inbox])
        XCTAssertEqual(CommandMenu.groups(query: "new", sessions: sessions, orchestrator: true).flatMap(\.items), [.newSession])
    }

    func testNoMatchAsksTheOrchestrator() {
        let groups = CommandMenu.groups(query: " why is CI red ", sessions: sessions, orchestrator: true)
        XCTAssertEqual(groups.flatMap(\.items), [.ask("why is CI red")])
        XCTAssertEqual(groups[0].items[0].label, "Ask the Orchestrator about “why is CI red”")
        XCTAssertTrue(CommandMenu.groups(query: "why is CI red", sessions: sessions, orchestrator: false).isEmpty)
    }

    func testFindASettingSearchesTitlesAndPages() {
        let items = CommandMenu.settingGroups(query: "beta").flatMap(\.items)
        XCTAssertEqual(items, [.setting("Include beta releases", page: "general")])
        XCTAssertEqual(items[0].hint, "General")
        XCTAssertTrue(CommandMenu.settingGroups(query: "sharing").flatMap(\.items).contains(.setting("Upload sessions", page: "sharing")))
        XCTAssertTrue(CommandMenu.settingGroups(query: "zzz").isEmpty)
        XCTAssertEqual(CommandMenu.settingGroups(query: "").first?.items.count, CommandMenu.settingsIndex.count)
    }
}
