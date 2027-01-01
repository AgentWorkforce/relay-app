import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

final class UploadedChatHistoryTests: XCTestCase {
    private let id = "cse_01V4fkYC9njxRNbCrYoDVVpy"

    private func row(included: Bool = true, status: UploadShareStatus = .uploaded,
                     source: String = "claude", originator: String? = "claude-desktop",
                     sessionID: String? = nil) -> LocalSessionRow {
        let upload = UploadSession(included: included, isAgent: false, originator: originator,
            sessionId: sessionID ?? id, source: source, status: status, title: "Chat")
        return LocalSessionRow.merge(uploads: [upload], sessions: [])[0]
    }

    private func entry(_ id: String, text: String? = nil) -> LocalTranscriptEntry {
        LocalTranscriptEntry(id: id, kind: "text", role: "user", text: text ?? id, timestampMs: 0, truncated: false)
    }

    private func scope(_ workspace: String = "workspace") -> TranscriptReadScope {
        TranscriptReadScope(connection: 1, identity: 1, site: "https://relay.example", person: "person", workspace: workspace)
    }

    func testOnlyExplicitUploadedDesktopChatIsEligible() {
        XCTAssertEqual(UploadedChatHistory.sessionID(for: row()), id)
        for other in [row(included: false), row(status: .queued), row(status: .notShared),
                      row(source: "codex"), row(originator: "cli"), row(originator: nil),
                      row(sessionID: "cse_short"), row(sessionID: "cse_aaaaaaaaaaaaaaaa/path")] {
            XCTAssertNil(UploadedChatHistory.sessionID(for: other))
        }
        let wrong = LocalSession(live: true, suggestedName: "wrong", target: Target(id: "other", kind: .claudeCloud), title: "Other")
        let mismatched = row().withLatestSources(upload: nil, relay: wrong)
        XCTAssertNil(UploadedChatHistory.sessionID(for: mismatched))
    }

    func testOpaqueBackwardPagesPrependAndDedupe() throws {
        var pages = UploadedChatPages()
        try pages.append(CloudTranscriptPage(entries: [entry("d"), entry("c")], nextCursor: "opaque:older"))
        XCTAssertEqual(pages.cursor, "opaque:older")
        XCTAssertFalse(pages.complete)
        try pages.append(CloudTranscriptPage(entries: [entry("c"), entry("b"), entry("a")]))
        XCTAssertEqual(pages.entries.map(\.id), ["a", "b", "c", "d"])
        XCTAssertTrue(pages.complete)
    }

    func testRepeatedCursorAndChangedEntryPreserveVisiblePartialCopy() throws {
        var pages = UploadedChatPages()
        try pages.append(CloudTranscriptPage(entries: [entry("b")], nextCursor: "older"))
        XCTAssertThrowsError(try pages.append(CloudTranscriptPage(entries: [entry("a")], nextCursor: "older")))
        XCTAssertThrowsError(try pages.append(CloudTranscriptPage(entries: [entry("b", text: "changed")])))
        XCTAssertEqual(pages.entries, [entry("b")])
        XCTAssertFalse(pages.complete)
    }

    func testEmptyTerminalAndBoundedPartialHaveDifferentStates() throws {
        var empty = UploadedChatPages()
        try empty.append(CloudTranscriptPage(entries: []))
        XCTAssertTrue(empty.complete)
        var bounded = UploadedChatPages()
        for number in 0..<200 {
            try bounded.append(CloudTranscriptPage(entries: [], nextCursor: "page-\(number)"))
        }
        XCTAssertThrowsError(try bounded.append(CloudTranscriptPage(entries: [])))
        XCTAssertFalse(bounded.complete)
    }

    @MainActor
    func testLocalDefaultAndFollowStayLocalUntilExplicitUploadedChoice() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.transcript") { _ in
            ["entries": [["id": "local", "role": "assistant", "kind": "text", "text": "Current local text",
                           "timestamp_ms": 3, "truncated": false]], "next_cursor": NSNull()] as [String: Any]
        }
        core.on("sessions.cloud_transcript") { params in
            let older = params["cursor"] as? String == "opaque:older"
            return ["entries": [["id": older ? "a" : "b", "role": "user", "kind": "text",
                 "text": "Uploaded text", "timestamp_ms": older ? 1 : 2, "truncated": false]],
                "next_cursor": older ? NSNull() : "opaque:older"] as [String: Any]
        }
        let model = LocalTranscriptModel(row: row(), client: CoreClient(socketPath: core.path))
        let current = scope()
        model.setReadScope { current }
        await model.load()
        XCTAssertFalse(model.usesUploadedCopy)
        XCTAssertEqual(model.entries.map(\.id), ["local"])
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 0)
        await model.follow(nil)
        XCTAssertEqual(core.callCount("sessions.transcript"), 2)
        XCTAssertEqual(core.lastParams("sessions.transcript")?["following"] as? Bool, true)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 0)
        await model.readUploadedCopy()
        XCTAssertTrue(model.usesUploadedCopy)
        XCTAssertEqual(model.entries.map(\.id), ["a", "b"])
        XCTAssertNil(model.error)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 2)
        XCTAssertEqual(core.lastParams("sessions.cloud_transcript")?["session_id"] as? String, id)
        XCTAssertEqual(core.lastParams("sessions.cloud_transcript")?["source"] as? String, "claude")
        XCTAssertEqual(core.lastParams("sessions.cloud_transcript")?["cursor"] as? String, "opaque:older")
        await model.follow(nil)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 2)
        XCTAssertEqual(core.callCount("sessions.transcript"), 2)
        await model.readLocalTranscript()
        XCTAssertFalse(model.usesUploadedCopy)
        XCTAssertEqual(model.entries.map(\.id), ["local"])
        XCTAssertEqual(core.callCount("sessions.transcript"), 3)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 2)
        for method in ["agents.transcript", "uploader.sessions.include", "uploader.resume", "agents.register"] {
            XCTAssertEqual(core.callCount(method), 0, method)
        }
    }

    @MainActor
    func testLocalFailureDoesNotAutomaticallyReadUploadedCopy() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.transcript") { _ in
            throw FakeCore.Failure(kind: "timeout", message: "Local transcript unavailable")
        }
        core.on("sessions.cloud_transcript") { _ in
            ["entries": [["id": "shared", "role": "user", "kind": "text", "text": "Uploaded text",
                           "timestamp_ms": 1, "truncated": false]], "next_cursor": NSNull()] as [String: Any]
        }
        let model = LocalTranscriptModel(row: row(), client: CoreClient(socketPath: core.path))
        let current = scope()
        model.setReadScope { current }
        await model.load()
        XCTAssertFalse(model.usesUploadedCopy)
        XCTAssertEqual(model.error, "Local transcript unavailable")
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 0)
        await model.readUploadedCopy()
        XCTAssertTrue(model.usesUploadedCopy)
        XCTAssertEqual(model.entries.map(\.id), ["shared"])
        XCTAssertNil(model.error)
        XCTAssertEqual(core.callCount("sessions.transcript"), 1)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 1)
    }

    @MainActor
    func testCloudRefusalIsVisibleAndNeverFallsBackToProvider() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.cloud_transcript") { _ in
            throw FakeCore.Failure(kind: "forbidden", message: "This uploaded copy is unavailable")
        }
        let model = LocalTranscriptModel(row: row(), client: CoreClient(socketPath: core.path))
        let current = scope()
        model.setReadScope { current }
        await model.readUploadedCopy()
        XCTAssertEqual(model.error, "This uploaded copy is unavailable")
        XCTAssertTrue(model.entries.isEmpty)
        XCTAssertFalse(model.loading)
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 1)
        XCTAssertEqual(core.callCount("sessions.transcript"), 0)
    }

    @MainActor
    func testScopeDriftDropsResponseAndCannotRetargetOldRow() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.cloud_transcript") { _ in
            ["entries": [["id": "old", "role": "user", "kind": "text", "text": "Old workspace",
                           "timestamp_ms": 0, "truncated": false]], "next_cursor": NSNull()] as [String: Any]
        }
        let model = LocalTranscriptModel(row: row(), client: CoreClient(socketPath: core.path))
        let original = scope(), changed = scope("other-workspace")
        var scopeReads = 0
        model.setReadScope {
            scopeReads += 1
            return scopeReads < 4 ? original : changed
        }
        await model.readUploadedCopy()
        XCTAssertTrue(model.entries.isEmpty)
        XCTAssertEqual(model.error, UploadedChatHistory.scopeChanged)
        model.setReadScope { original }
        await model.load()
        XCTAssertEqual(core.callCount("sessions.cloud_transcript"), 1)
        XCTAssertEqual(core.callCount("sessions.transcript"), 0)
    }
}
