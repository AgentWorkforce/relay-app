import XCTest
@testable import RelayDesktopCore

final class NewSessionTests: XCTestCase {
    func testStartNeedsAPromptAndAnAbsoluteFolder() {
        XCTAssertNil(NewSessionStart(tool: .claude, directory: "/repo", prompt: "  \n "))
        XCTAssertNil(NewSessionStart(tool: .claude, directory: "repo", prompt: "Fix it"))
        XCTAssertNil(NewSessionStart(tool: .claude, directory: "/re\0po", prompt: "Fix it"))
        let start = NewSessionStart(tool: .codex, directory: "/Users/o'neil/repo", prompt: "  Fix the login's test\n")
        XCTAssertEqual(start?.shellLine, "cd -- '/Users/o'\"'\"'neil/repo' && codex 'Fix the login'\"'\"'s test'")
    }

    func testAPromptIsNeverReadAsAnOption() {
        let start = NewSessionStart(tool: .claude, directory: "/repo", prompt: "--dangerously-skip-permissions")
        XCTAssertEqual(start?.prompt, " --dangerously-skip-permissions")
        XCTAssertEqual(start?.shellLine, "cd -- '/repo' && claude ' --dangerously-skip-permissions'")
    }

    func testProjectsAreRecentFoldersOnce() {
        let now = Date()
        let projects = NewSessionStart.projects([
            ("/a", now.addingTimeInterval(-100)), ("relative", now), ("/b", now),
            ("/a", now.addingTimeInterval(-10)), ("/", now), ("/c", nil),
        ])
        XCTAssertEqual(projects, ["/b", "/a", "/c"])
        XCTAssertEqual(NewSessionStart.projectName("/Users/me/relay-app"), "relay-app")
        XCTAssertEqual(NewSessionCopy.started(.claude, machine: "MacBook Pro"), "Started Claude Code on MacBook Pro")
    }
}
