import XCTest
@testable import RelayDesktopCore

@MainActor
final class LocalAssistantConnectionTests: XCTestCase {
    private var params: SkipAskParams { SkipAskParams(page: SkipPage(text: "One session", title: "Sessions"), question: "What needs me?") }
    private func local(_ core: FakeCore) {
        core.on("skip_panel.state") { _ in ["available": true, "backend": "local_provider", "provider": "codex", "enabled": true, "enabled_by_environment": false] }
    }

    func testStreamingOwnsOneConnectionDuringConcurrentBackgroundReads() async throws {
        let core = FakeCore()
        defer { core.stop() }
        local(core)
        let owner = Locked<Int?>(nil)
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_stream") { _ in
            owner.value = core.connectionIDs("skip_panel.ask_stream").last
            return ["id": "local-question"]
        }
        core.on("skip_panel.ask_read") { _ in
            guard core.connectionIDs("skip_panel.ask_read").last == owner.value else {
                throw FakeCore.Failure(kind: "not_found", message: "Not this connection.")
            }
            release.wait()
            return ["seq": 1, "text": "Done", "tool": NSNull(), "answer": ["message": "Done", "suggestions": [], "actions": []]]
        }
        core.on("test.background") { _ in ["ok": true] }
        let client = CoreClient(socketPath: core.path)
        let params = params
        let asking = Task { try await client.localAssistantAnswer(params) }
        _ = await eventually { core.callCount("skip_panel.ask_read") == 1 }
        let connection = try XCTUnwrap(owner.value)
        var background: [Task<Void, Error>] = []
        for _ in 0..<12 {
            background.append(Task {
                let _: [String: Bool] = try await client.call("test.background", NoParams())
            })
        }
        for read in background { try await read.value }
        XCTAssertTrue(core.connectionIDs("test.background").allSatisfy { $0 != connection })
        do {
            let _: SkipAskProgress = try await client.call(CoreMethod.skipPanelAskRead, SkipAskReadParams(id: "local-question", seen: 0))
            XCTFail("another pooled connection must not read the answer")
        } catch let error as CoreError { XCTAssertEqual(error.kind, "not_found") }
        release.signal()
        let answer = try await asking.value
        XCTAssertEqual(answer.message, "Done")
        XCTAssertEqual(core.connectionIDs("skip_panel.state"), [connection])
        XCTAssertEqual(core.connectionIDs("skip_panel.ask_stream"), [connection])
        XCTAssertEqual(core.connectionIDs("skip_panel.ask_read").filter { $0 == connection }, [connection])
        let closed = await eventually { core.connectionClosed(connection) }
        XCTAssertTrue(closed)
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
    }

    func testCancellationClosesTheOwnedSocketAndNeverReplays() async throws {
        let core = FakeCore()
        defer { core.stop() }
        local(core)
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_stream") { _ in ["id": "local-question"] }
        core.on("skip_panel.ask_read") { _ in
            release.wait()
            return ["seq": 1, "text": "Late", "tool": NSNull(), "answer": NSNull()]
        }
        let client = CoreClient(socketPath: core.path)
        let params = params
        let asking = Task { try await client.localAssistantAnswer(params) }
        _ = await eventually { core.callCount("skip_panel.ask_read") == 1 }
        let connection = try XCTUnwrap(core.connectionIDs("skip_panel.ask_stream").last)
        asking.cancel()
        do { _ = try await asking.value; XCTFail("cancelled question returned an answer") }
        catch { XCTAssertTrue(error is CancellationError) }
        release.signal()
        let closed = await eventually { core.connectionClosed(connection) }
        XCTAssertTrue(closed)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 1)
        XCTAssertEqual(core.callCount("skip_panel.ask_cancel"), 0, "closing its own connection terminates the provider")
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
    }

    func testClientResetClosesAnActiveOwnedQuestion() async throws {
        let core = FakeCore()
        defer { core.stop() }
        local(core)
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("skip_panel.ask_stream") { _ in ["id": "local-question"] }
        core.on("skip_panel.ask_read") { _ in
            release.wait()
            return ["seq": 1, "text": "Late", "tool": NSNull(), "answer": NSNull()]
        }
        let client = CoreClient(socketPath: core.path)
        let params = params
        let asking = Task { try await client.localAssistantAnswer(params) }
        _ = await eventually { core.callCount("skip_panel.ask_read") == 1 }
        let connection = try XCTUnwrap(core.connectionIDs("skip_panel.ask_stream").last)
        client.reset()
        do { _ = try await asking.value; XCTFail("reset returned an answer") }
        catch let error as CoreError { XCTAssertEqual(error.kind, "core_unreachable") }
        release.signal()
        let closed = await eventually { core.connectionClosed(connection) }
        XCTAssertTrue(closed)
        XCTAssertEqual(core.callCount("skip_panel.ask_stream"), 1)
    }

    func testOwnedConnectionRechecksTheLocalBackendBeforeSending() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("skip_panel.state") { _ in ["enabled": true, "enabled_by_environment": false] }
        core.on("skip_panel.ask") { _ in ["message": "Hosted", "suggestions": [], "actions": []] }
        let client = CoreClient(socketPath: core.path)
        do { _ = try await client.localAssistantAnswer(params); XCTFail("legacy core admitted a local question") }
        catch let error as CoreError { XCTAssertEqual(error.kind, "refused") }
        catch { XCTFail("unexpected failure: \(error)") }
        XCTAssertEqual(core.callCount("skip_panel.ask"), 0)
    }
}
