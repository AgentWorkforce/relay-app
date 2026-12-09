import Darwin
import Foundation
@testable import RelayDesktop
@testable import RelayDesktopCore

/// An in-process stand-in for `agent-relay-probe serve`: the bridge's
/// NDJSON JSON-RPC over a real Unix socket, with handlers per method and
/// events pushed to subscribed connections. No core, broker or harness runs.
final class FakeCore: @unchecked Sendable {
    struct Failure: Error {
        let kind: String
        let message: String
        /// Further `data` fields beside `kind` and `retryable`.
        var data: [String: Any] = [:]
    }

    typealias Handler = ([String: Any]) throws -> Any

    let path: String
    private let listener: Int32
    private let lock = NSLock()
    private let writeLock = NSLock()
    private var handlers: [String: Handler] = [:]
    private var subscribers: [Int32] = []
    private var connections: [Int32] = []
    private var seq = 0
    private var nextConnectionID = 0
    private var calledConnections: [String: [Int]] = [:]
    private var closedConnections = Set<Int>()
    private var stopped = false
    private(set) var calls: [(method: String, params: [String: Any])] = []
    var beforeReply: ((String) -> Void)?
    var daemonVersion = "1.0.0"
    var pid = 4242
    var bridgeVersion = CoreBridgeVersion.current
    var topics = ["status"]
    var status: [String: Any]

    init(path: String = "/tmp/rdt-\(UUID().uuidString.prefix(8)).sock", pid: Int = 4242) {
        self.path = path
        self.pid = pid
        unlink(path)
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        withUnsafeMutableBytes(of: &address.sun_path) { buffer in
            buffer.copyBytes(from: bytes)
            buffer[bytes.count] = 0
        }
        _ = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        listen(fd, 16)
        listener = fd
        status = FakeCore.snapshot(revision: 1, account: ["state": "signed_out"], pid: pid)
        handlers["tools.status"] = { _ in FakeCore.toolsReport() }
        let thread = Thread { [weak self] in self?.acceptLoop() }
        thread.start()
    }

    deinit { stop() }

    /// Stops once. Every descriptor is closed exactly once, by the thread
    /// that uses it: closing one another thread may still use would let it
    /// act on whatever reuses the number, such as the next test's listener.
    /// Connections are shut down here and closed by their serving threads;
    /// a connection to the socket wakes the accept loop, which closes the
    /// listener.
    func stop() {
        lock.lock()
        guard !stopped else {
            lock.unlock()
            return
        }
        stopped = true
        subscribers = []
        // Serving threads remove and close under this lock. Keep their
        // descriptors owned until all shutdown calls have completed.
        for fd in connections { shutdown(fd, SHUT_RDWR) }
        lock.unlock()
        if let wake = try? CoreConnection(path: path) { wake.close() }
        unlink(path)
    }

    static func snapshot(revision: Int, account: [String: Any], pid: Int = 4242, push: [String: Any] = [:]) -> [String: Any] {
        var fullAccount: [String: Any] = [:]
        fullAccount.merge(account) { $1 }
        return [
            "revision": revision,
            "daemon": ["version": "1.0.0", "bridge_version": 2, "pid": pid, "started_at_ms": 1, "socket": "/tmp/x"],
            "machine": ["host_name": "Mac.local", "machine_prefix": "mac"],
            "workspace": ["state": "found", "base_url": "https://cast.agentrelay.com",
                          "workspace_id": "rw_1", "workspace_name": "Acme", "verification": "verified", "checked_at_ms": 1],
            "push": push,
            "agents": ["store_error": NSNull(), "delivery_error": NSNull()],
            "account": fullAccount,
        ]
    }

    static let signedIn: [String: Any] = [
        "auth_health": "ready", "auth_checked_at": 1,
        "state": "signed_in", "site_url": "https://agentrelay.com", "workspace_id": "0f8fad5b-d9cb-469f-a165-70867728950e",
        "person": ["id": "user_1", "name": "Ada", "email": "ada@example.com", "avatar_url": NSNull()],
    ]

    static func toolsReport(onboardingComplete: Bool = true, tools: [[String: Any]] = []) -> [String: Any] {
        ["onboarding_complete": onboardingComplete, "account_health": "ready", "tools": tools]
    }

    /// Closes every event (subscribe) connection, as a core does when its
    /// event stream ends; the listener keeps accepting.
    func dropSubscribers() {
        lock.withLock { subscribers.forEach { shutdown($0, SHUT_RDWR) } }
    }

    /// Closes every open connection without answering, as a core does when
    /// it exits on `daemon.shutdown`; the listener keeps accepting.
    func dropConnections() {
        lock.withLock { connections.forEach { shutdown($0, SHUT_RDWR) } }
    }

    func on(_ method: String, _ handler: @escaping Handler) {
        lock.withLock { handlers[method] = handler }
    }

    /// Stops answering and offering `method`, as a core without it.
    func forget(_ method: String) {
        lock.withLock { handlers[method] = nil }
    }

    func callCount(_ method: String) -> Int {
        lock.withLock { calls.filter { $0.method == method }.count }
    }

    func allParams(_ method: String) -> [[String: Any]] {
        lock.withLock { calls.filter { $0.method == method }.map { $0.params } }
    }

    func lastParams(_ method: String) -> [String: Any]? {
        lock.withLock { calls.last { $0.method == method }?.params }
    }

    func connectionIDs(_ method: String) -> [Int] {
        lock.withLock { calledConnections[method] ?? [] }
    }

    func connectionClosed(_ id: Int) -> Bool { lock.withLock { closedConnections.contains(id) } }

    /// Publishes one event to every subscribed connection.
    func publish(_ topic: String, _ data: Any) {
        lock.lock()
        seq += 1
        let event: [String: Any] = ["jsonrpc": "2.0", "method": "event", "params": ["topic": topic, "seq": seq, "data": data]]
        let targets = subscribers
        lock.unlock()
        for fd in targets { send(event, to: fd) }
    }

    func setStatus(_ snapshot: [String: Any]) {
        lock.withLock { status = snapshot }
        publish("status", snapshot)
    }

    private func acceptLoop() {
        while true {
            let fd = accept(listener, nil, nil)
            let stopping = lock.withLock { stopped }
            if fd < 0 && errno == EINTR && !stopping { continue }
            if fd < 0 || stopping {
                if fd >= 0 { close(fd) }
                close(listener)
                return
            }
            let registered = lock.withLock { () -> Int? in
                guard !stopped else { return nil }
                connections.append(fd)
                nextConnectionID += 1
                return nextConnectionID
            }
            guard let connectionID = registered else {
                close(fd)
                close(listener)
                return
            }
            Thread { [weak self] in self?.serve(fd, connectionID: connectionID) }.start()
        }
    }

    private func serve(_ fd: Int32, connectionID: Int) {
        var buffer = Data()
        var chunk = [UInt8](repeating: 0, count: 65_536)
        while true {
            let count = read(fd, &chunk, chunk.count)
            if count <= 0 { break }
            buffer.append(chunk, count: count)
            while let newline = buffer.firstIndex(of: 0x0A) {
                // Keep the test server's temporary Foundation objects out of
                // the client's memory measurements during sustained traffic.
                autoreleasepool {
                    let line = Data(buffer[buffer.startIndex..<newline])
                    buffer = Data(buffer[buffer.index(after: newline)...])
                    guard let request = try? JSONSerialization.jsonObject(with: line) as? [String: Any] else { return }
                    respond(to: request, on: fd, connectionID: connectionID)
                }
            }
        }
        // Under the write lock: a publish never writes to this number once
        // it is closed and reused.
        writeLock.withLock {
            lock.withLock {
                subscribers.removeAll { $0 == fd }
                connections.removeAll { $0 == fd }
                closedConnections.insert(connectionID)
            }
            close(fd)
        }
    }

    private func respond(to request: [String: Any], on fd: Int32, connectionID: Int) {
        let id = request["id"] ?? NSNull()
        let method = request["method"] as? String ?? ""
        let params = request["params"] as? [String: Any] ?? [:]
        lock.withLock {
            calls.append((method, params))
            calledConnections[method, default: []].append(connectionID)
        }
        beforeReply?(method)
        var reply: [String: Any] = ["jsonrpc": "2.0", "id": id]
        switch method {
        case "hello":
            guard params["bridge_version"] as? Int == bridgeVersion else {
                reply["error"] = ["code": -32000, "message": "Bridge versions differ.",
                                  "data": ["kind": "bridge_version_mismatch", "retryable": false]]
                send(reply, to: fd)
                return
            }
            reply["result"] = ["bridge_version": bridgeVersion, "daemon_version": daemonVersion, "pid": pid,
                               "methods": Array(lock.withLock { handlers.keys }), "topics": topics]
        case "subscribe":
            // Subscribed before the reply goes out, as the core does, so no
            // event published meanwhile is lost.
            let snapshot = lock.withLock { () -> [String: Any] in
                subscribers.append(fd)
                return status
            }
            reply["result"] = ["topics": params["topics"] ?? [], "status": snapshot]
            send(reply, to: fd)
            return
        default:
            let handler = lock.withLock { handlers[method] }
            if let handler {
                do {
                    reply["result"] = try handler(params)
                } catch let failure as Failure {
                    var data: [String: Any] = ["kind": failure.kind, "retryable": false]
                    data.merge(failure.data) { $1 }
                    reply["error"] = ["code": -32000, "message": failure.message, "data": data]
                } catch {
                    reply["error"] = ["code": -32603, "message": "\(error)", "data": ["kind": "internal", "retryable": false]]
                }
            } else {
                reply["result"] = [String: Any]()
            }
        }
        send(reply, to: fd)
    }

    private func send(_ object: [String: Any], to fd: Int32) {
        guard var data = try? JSONSerialization.data(withJSONObject: object) else { return }
        data.append(0x0A)
        // One line per write call, whole: a partial write would split the frame.
        writeLock.withLock {
            guard lock.withLock({ connections.contains(fd) }) else { return }
            data.withUnsafeBytes { raw in
                guard var pointer = raw.baseAddress else { return }
                var remaining = raw.count
                while remaining > 0 {
                    // A peer can disconnect while a reply/event is being sent.
                    let written = Darwin.send(fd, pointer, remaining, MSG_NOSIGNAL)
                    if written < 0 {
                        if errno == EINTR { continue }
                        return
                    }
                    remaining -= written
                    pointer = pointer.advanced(by: written)
                }
            }
        }
    }
}

/// The LaunchAgent, without launchd.
final class FakeService: CoreService {
    var status: CoreServiceStatus
    var installationProblem: String?
    var registrationStatus: CoreServiceStatus = .enabled
    var registrationError: Error?
    var startupError: Error?
    var repairsSpawnFailure = false
    var spawnRepairStatus: CoreServiceStatus?
    private(set) var spawnRepairChecks = 0
    var spawnRepairError: Error?
    var handlesUpdateReload = false
    var updateReloadError: Error?
    private(set) var updateReloads = 0
    var binaryIdentity: String? = "build-1"
    private(set) var startsAtLogin = true
    private(set) var registered = 0
    private(set) var unregistered = 0
    private(set) var openedSettings = 0

    init(status: CoreServiceStatus) { self.status = status }

    /// The self-repair ladder's answer per step (`.none` past the end), how
    /// long each rung takes, and the steps asked for.
    var repairActions: [CoreRegistrationRepair.Action] = []
    var repairDelay: UInt64 = 0
    private(set) var repairSteps: [Int] = []
    private(set) var repairsInFlight = 0

    @MainActor func selfRepairAsync(step: Int) async throws -> CoreRegistrationRepair.Action {
        repairSteps.append(step)
        repairsInFlight += 1
        defer { repairsInFlight -= 1 }
        if repairDelay > 0 { try? await Task.sleep(nanoseconds: repairDelay) }
        return step < repairActions.count ? repairActions[step] : .none
    }

    func setStartsAtLogin(_ enabled: Bool) throws {
        if let startupError { throw startupError }
        startsAtLogin = enabled
    }

    func register() throws {
        registered += 1
        if let registrationError { throw registrationError }
        status = registrationStatus
    }

    func unregister() throws {
        unregistered += 1
        status = .notRegistered
    }

    func reloadForUpdate() throws -> Bool {
        guard handlesUpdateReload else { return false }
        updateReloads += 1
        if let updateReloadError { throw updateReloadError }
        return true
    }

    func recoverSpawnFailure() throws -> Bool {
        spawnRepairChecks += 1
        if let spawnRepairError { throw spawnRepairError }
        if repairsSpawnFailure {
            repairsSpawnFailure = false
            if let spawnRepairStatus { status = spawnRepairStatus }
            return true
        }
        return false
    }

    func openSystemSettings() { openedSettings += 1 }

}

/// A flag that fires once, from any thread.
final class OneShot: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    var fired: Bool { lock.withLock { done } }
    /// True only for the first call.
    func fire() -> Bool {
        lock.withLock {
            if done { return false }
            done = true
            return true
        }
    }
}

/// Waits for `condition` on the main actor, up to `timeout`.
@MainActor
func eventually(_ timeout: TimeInterval = 5, _ condition: () -> Bool) async -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if condition() { return true }
        try? await Task.sleep(nanoseconds: 20_000_000)
    }
    return condition()
}

final class FakeLoginItem: LoginItemManaging {
    var isEnabled = true
    var needsApproval = false
    var refusesChange = false
    func setEnabled(_ enabled: Bool) -> Bool {
        guard !refusesChange else { return false }
        isEnabled = enabled
        return true
    }
    func removeIfUnavailable() {}
}
