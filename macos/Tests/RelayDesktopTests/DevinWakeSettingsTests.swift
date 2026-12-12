import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

@MainActor
final class DevinWakeSettingsTests: XCTestCase {
    private func state(_ enabled: Bool) -> DevinWakeState {
        DevinWakeState(available: true, configured: true, connected: true,
                       detail: enabled ? "On" : "Off", enabled: enabled)
    }

    /// Releasing before entry also releases a request that starts after a
    /// timeout, so cleanup never leaves a checked continuation suspended.
    @MainActor
    private final class SuspendedResponse {
        let started: XCTestExpectation
        private(set) var hasStarted = false
        private var continuation: CheckedContinuation<DevinWakeState, Never>?
        private var released: DevinWakeState?

        init(started: XCTestExpectation) { self.started = started }

        func response() async -> DevinWakeState {
            if let released { return released }
            return await withCheckedContinuation {
                continuation = $0
                hasStarted = true
                started.fulfill()
            }
        }

        func release(_ state: DevinWakeState) {
            guard released == nil else { return }
            released = state
            let pending = continuation
            continuation = nil
            pending?.resume(returning: state)
        }
    }

    func testWorkspaceChangeDiscardsAnOldToggleResponse() async {
        let response = SuspendedResponse(started: expectation(description: "old workspace toggle entered"))
        let finished = expectation(description: "old workspace toggle finished")
        let model = DevinWakeSettingsModel(read: { self.state(false) }, write: { _ in
            await response.response()
        })
        await model.refresh(identity: ["site", "workspace-one", "account"])
        let toggle = Task {
            await model.change(true)
            finished.fulfill()
        }
        defer {
            toggle.cancel()
            response.release(state(false))
        }
        await fulfillment(of: [response.started], timeout: 5)
        guard response.hasStarted else { return }
        XCTAssertTrue(model.busy)
        await model.refresh(identity: ["site", "workspace-two", "account"])
        XCTAssertFalse(model.busy)
        response.release(state(true))
        await fulfillment(of: [finished], timeout: 5)
        XCTAssertEqual(model.status?.enabled, false)
        XCTAssertNil(model.error)
    }

    func testARefreshDuringAToggleRunsAfterTheWriteInsteadOfBeingDropped() async {
        var reads = 0
        let response = SuspendedResponse(started: expectation(description: "toggle entered before refresh"))
        let finished = expectation(description: "toggle and queued refresh finished")
        let model = DevinWakeSettingsModel(read: {
            reads += 1
            return self.state(false)
        }, write: { _ in
            await response.response()
        })
        await model.refresh(identity: ["connection"])
        let toggle = Task {
            await model.change(true)
            finished.fulfill()
        }
        defer {
            toggle.cancel()
            response.release(state(false))
        }
        await fulfillment(of: [response.started], timeout: 5)
        guard response.hasStarted else { return }
        await model.refresh(identity: ["connection"])
        XCTAssertEqual(reads, 1, "Refresh waits for the write it supersedes")
        response.release(state(true))
        await fulfillment(of: [finished], timeout: 5)
        XCTAssertEqual(reads, 2)
        XCTAssertEqual(model.status?.enabled, false)
        XCTAssertFalse(model.busy)
    }

    func testAccountOrConnectionChangeDiscardsAnOldStatusResponse() async {
        var reads = 0
        let response = SuspendedResponse(started: expectation(description: "old account status entered"))
        let finished = expectation(description: "old account status finished")
        let model = DevinWakeSettingsModel(read: {
            reads += 1
            if reads == 1 { return await response.response() }
            return self.state(false)
        }, write: { _ in self.state(true) })
        let oldRead = Task {
            await model.refresh(identity: ["old-connection", "old-account"])
            finished.fulfill()
        }
        defer {
            oldRead.cancel()
            response.release(state(false))
        }
        await fulfillment(of: [response.started], timeout: 5)
        guard response.hasStarted else { return }
        await model.refresh(identity: ["new-connection", "new-account"])
        response.release(state(true))
        await fulfillment(of: [finished], timeout: 5)
        XCTAssertEqual(model.status?.enabled, false)
        XCTAssertFalse(model.busy)
    }
}
