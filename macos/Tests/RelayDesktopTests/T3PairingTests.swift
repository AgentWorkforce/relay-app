import XCTest
@testable import RelayDesktopCore
@testable import RelayDesktop

final class T3PairingTests: XCTestCase {
    func testLocalThreadDeepLinkHasBothIDsAndNoPrompt() {
        func session(_ target: String, kind: SessionKind = .t3, live: Bool = true, running: Bool? = nil) -> LocalSession {
            Fixture.localSession(target: Target(id: target, kind: kind), title: "Local thread", live: live, running: running)
        }
        let local = session("env:local/thread-1")
        XCTAssertEqual(T3ThreadLink.url(for: local)?.absoluteString, "t3code://threads/env:local/thread-1")
        XCTAssertEqual(local.target.kind.label, "T3 Code")
        XCTAssertNil(local.uploadKey)
        XCTAssertNil(T3ThreadLink.url(for: nil))
        XCTAssertNil(T3ThreadLink.url(for: session("env/thread", kind: .claudeTerminal)))
        XCTAssertNil(T3ThreadLink.url(for: session("env/thread", live: false)))
        XCTAssertNil(T3ThreadLink.url(for: session("env/thread", running: false)))
        for target in ["unknown", "env/..", "../thread", "env/thread?prompt=no", "env/thread%2Fother", "env/thread/extra"] {
            XCTAssertNil(T3ThreadLink.url(for: session(target)), target)
        }
    }

    @MainActor
    func testPairingOnlyOpensLoopbackBrowserAndRefreshesAfterApprovalAndDisconnect() async {
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("t3-\(UUID().uuidString.prefix(8)).sock").path
        let core = FakeCore(path: path)
        defer { core.stop() }
        let server = "http://127.0.0.1:4400"
        let authorization = server + "/oauth/mcp/authorize?state=test"
        core.on("t3.status") { _ in Self.status("off") }
        core.on("t3.connect") { params in
            XCTAssertEqual(params["server_url"] as? String, server)
            return ["authorization_url": authorization]
        }
        core.on("t3.complete") { _ in Self.status("connected", server: server) }
        core.on("t3.full_access") { params in
            XCTAssertEqual(params["enabled"] as? Bool, true)
            XCTAssertEqual(params["sign_in"] as? String, "pairing-one")
            return Self.status("connected", server: server, fullAccess: true)
        }
        core.on("t3.disconnect") { params in
            XCTAssertEqual(params["sign_in"] as? String, "pairing-one")
            return Self.status("off", warning: "Revocation could not be confirmed.")
        }
        let client = CoreClient(socketPath: path, requestTimeout: 3)
        let pairing = T3PairingModel(client: client)
        await pairing.load()
        XCTAssertEqual(pairing.provider.statusLabel, "Off")
        XCTAssertNil(T3PairingModel.browserURL("https://example.com/oauth/mcp/authorize"))
        XCTAssertNil(T3PairingModel.browserURL(server + "/oauth/mcp/token"))
        XCTAssertNotNil(T3PairingModel.browserURL("http://[::1]:4400/oauth/mcp/authorize"))

        var browser: [String] = []
        var refreshes = 0
        pairing.connect(server, open: { browser.append($0.absoluteString); return true }) { refreshes += 1 }
        let deadline = Date().addingTimeInterval(5)
        while pairing.busy && Date() < deadline {
            try? await Task.sleep(for: .milliseconds(25))
        }
        XCTAssertFalse(pairing.busy)
        XCTAssertEqual(browser, [authorization])
        XCTAssertEqual(pairing.provider.statusLabel, "Connected")
        XCTAssertEqual(pairing.status?.fullAccess, false)
        XCTAssertEqual(refreshes, 1)
        await pairing.change(fullAccess: true)
        XCTAssertEqual(pairing.status?.fullAccess, true)
        await pairing.change { refreshes += 1 }
        XCTAssertEqual(pairing.provider.statusLabel, "Off")
        XCTAssertEqual(pairing.status?.warning, "Revocation could not be confirmed.")
        XCTAssertEqual(refreshes, 2)
    }

    private static func status(_ state: String, server: String? = nil, fullAccess: Bool = false, warning: String? = nil) -> [String: Any] {
        var result: [String: Any] = ["state": state, "full_access": fullAccess, "pending": false]
        if let server {
            result["server_url"] = server
            result["sign_in"] = "pairing-one"
        }
        if let warning { result["warning"] = warning }
        return result
    }
}
