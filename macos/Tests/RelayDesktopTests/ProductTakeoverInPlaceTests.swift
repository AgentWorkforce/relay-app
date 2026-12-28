import Foundation
import XCTest
@testable import RelayDesktop

/// A site build copied over Agent Relay's app in place (Finder's Replace,
/// `ditto`): no Agent Relay bundle is left, but launchd keeps running Agent
/// Relay's core label from the same path, now the site build.
final class ProductTakeoverInPlaceTests: XCTestCase {
    static let hosted = "com.agentrelay.desktop"
    static let site = "com.agentrelay.desktop.app"
    static let bundles: Set<String> = ["/Applications/Agent Relay.app", "/Applications/Agent Relay Alpha.app"]

    private func siteTakeover(_ fixture: ProductTakeoverTests.Fixture, launchedAt: Date = Date()) -> ProductTakeover {
        ProductTakeover(bundleIdentifier: Self.site, bundleURL: fixture.ownBundle, homeDirectory: fixture.home,
                        applicationDirectories: [fixture.applications], supportDirectory: fixture.support,
                        launchedAt: launchedAt, system: fixture.os.system)
    }

    private var helper: String { "Contents/Helpers/Agent Relay Helper" }

    private func runInPlace(_ fixture: ProductTakeoverTests.Fixture) {
        fixture.os.loaded = ["\(Self.hosted).core"]
        fixture.os.programs["\(Self.hosted).core"] = fixture.ownBundle.appendingPathComponent(helper).path
    }

    private func write(_ text: String, to url: URL) throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: url)
    }

    private func json(_ url: URL) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    func testFindsOnlyAnotherProductsCoreRunningThisBundle() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        fixture.os.loaded.insert("com.example.relay.core.local")
        fixture.os.programs["com.example.relay.core.local"] = "/Applications/Example.app/\(helper)"
        fixture.os.loaded.insert("\(Self.site).core.session")
        fixture.os.programs["\(Self.site).core.session"] = fixture.ownBundle.appendingPathComponent(helper).path
        // Core-shaped labels that are not Agent Relay products, running
        // this bundle all the same.
        for label in ["com.example.worker.core", "com.agentrelay.desktop.dev.core", "com.agentrelay.desktop.app.dev.core.local"] {
            fixture.os.loaded.insert(label)
            fixture.os.programs[label] = fixture.ownBundle.appendingPathComponent(helper).path
        }

        XCTAssertEqual(siteTakeover(fixture).inPlaceProducts(), [Self.hosted: ["\(Self.hosted).core"]],
                       "another product's core elsewhere, this build's own core, a label outside Agent Relay's products and a development build's are not in place")
        XCTAssertEqual(fixture.os.verified, ["Agent Relay (running) \(Self.site)", "Agent Relay.app \(Self.site)"],
                       "this app's own signature is checked once, on its running code and on its bundle")
    }

    func testNothingIsInPlaceWhenThisAppIsNotSignedAsItself() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        fixture.os.unsigned.insert(fixture.ownBundle.lastPathComponent)

        XCTAssertEqual(siteTakeover(fixture).inPlaceProducts(), [:])
        XCTAssertEqual(siteTakeover(fixture).run(), [])
        XCTAssertEqual(fixture.os.events, [], "nothing is stopped, moved or retired")
        XCTAssertTrue(fixture.os.loaded.contains("\(Self.hosted).core"))
        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                       Self.hosted)
    }

    func testAResumedCarryOnlyResumesAgentRelaysOwnProducts() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        XCTAssertEqual(siteTakeover(fixture).pendingInPlace(), [])
        fixture.os.domains[Self.site, default: [:]][ProductTakeover.inPlacePendingKey] =
            [Self.hosted, "com.example.worker", "com.agentrelay.desktop.dev"]
        XCTAssertEqual(siteTakeover(fixture).pendingInPlace(), [Self.hosted],
                       "a label outside Agent Relay's products and a development build's are never resumed")
    }

    func testAnUnsignedCopyResumesNothingAnEarlierLaunchLeft() throws {
        for remembered in [false, true] {
            let fixture = try ProductTakeoverTests.Fixture()
            defer { fixture.remove() }
            // An earlier, signed launch left a carry pending, or remembered
            // the product, and its core is loaded again from this bundle.
            runInPlace(fixture)
            try fixture.data(for: Self.hosted)
            fixture.os.domains[Self.site, default: [:]][remembered ? ProductTakeover.replacedKey : ProductTakeover.inPlacePendingKey] =
                [Self.hosted]
            fixture.os.unsigned.insert(fixture.ownBundle.lastPathComponent)

            XCTAssertEqual(siteTakeover(fixture).run(), [])
            XCTAssertEqual(fixture.os.events, [], "nothing is stopped, moved or retired")
            XCTAssertTrue(fixture.os.loaded.contains("\(Self.hosted).core"))
            XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                           Self.hosted)
            XCTAssertFalse(FileManager.default.fileExists(atPath: fixture.support.appendingPathComponent(Self.site).path))
        }
    }

    func testThisAppsSignatureIsCheckedAgainRightBeforeAnythingIsReplaced() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        // Signed while detection runs, not by the time it is acted on.
        let own = fixture.ownBundle
        fixture.os.afterVerify = { [weak os = fixture.os] url in
            if url == own { os?.unsigned.insert(url.lastPathComponent) }
        }

        XCTAssertEqual(siteTakeover(fixture).run(), [])
        XCTAssertEqual(fixture.os.verified, ["Agent Relay (running) \(Self.site)", "Agent Relay.app \(Self.site)",
                                             "Agent Relay (running) \(Self.site)", "Agent Relay.app \(Self.site)"])
        XCTAssertEqual(fixture.os.events, [], "nothing is stopped, moved or retired")
        XCTAssertTrue(fixture.os.loaded.contains("\(Self.hosted).core"))
    }

    func testOnlyAgentRelaysOwnProductsCanBeReplacedInPlace() {
        XCTAssertTrue(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop"))
        XCTAssertTrue(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop.alpha"))
        XCTAssertTrue(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop.app"))
        XCTAssertFalse(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop.dev"))
        XCTAssertFalse(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop.app.dev"))
        XCTAssertFalse(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktopx"))
        XCTAssertFalse(ProductTakeover.isAgentRelayProduct("com.example.worker"))
        XCTAssertFalse(ProductTakeover.isAgentRelayProduct("com.agentrelay.desktop..x"))
    }

    func testAnInPlaceCoreIsStoppedItsDataCarriedAndItsSocketsAndHooksRetired() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        let pointers = fixture.home.appendingPathComponent(".agentworkforce/desktop")
        let hostedPointer = pointers.appendingPathComponent("relay-socket")
        let hostedCoreSocket = pointers.appendingPathComponent("core.sock")
        let sitePointer = pointers.appendingPathComponent("relay-socket.app")
        try write("/x/\(Self.hosted)/run/relay.sock\n", to: hostedPointer)
        try write("", to: hostedCoreSocket)
        try write("/x/\(Self.site)/run/relay.sock\n", to: sitePointer)
        let app = fixture.ownBundle.path
        let hostedHook = "'\(app)/\(helper)' claude-attestation-hook"
        let siteHook = "'\(app)/\(helper)' claude-attestation-hook --socket '\(fixture.support.path)/\(Self.site)/run/relay.sock'"
        let claude = fixture.home.appendingPathComponent(".claude/settings.json")
        try write("""
        {"model": "opus", "hooks": {"PreToolUse": [
          {"matcher": "mcp__agent-relay__.*", "hooks": [{"type": "command", "command": "\(hostedHook.replacingOccurrences(of: "\"", with: "\\\""))"}]},
          {"matcher": "mcp__agent-relay__.*", "hooks": [{"type": "command", "command": "\(siteHook.replacingOccurrences(of: "\"", with: "\\\""))"}]},
          {"matcher": "Bash", "hooks": [{"type": "command", "command": "echo mine"}]}
        ]}}
        """, to: claude)
        let codex = fixture.home.appendingPathComponent(".codex/hooks.json")
        try write("""
        {"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "'\(app)/\(helper)' codex-stop-hook"}]}]}}
        """, to: codex)

        XCTAssertEqual(siteTakeover(fixture).run(), [Self.hosted])

        XCTAssertEqual(fixture.os.events, [
            "bootout \(Self.hosted).core",
            "move \(Self.hosted) \(Self.site)",
            "remove relay-socket",
            "remove core.sock"
        ])
        XCTAssertTrue(fixture.os.loaded.isEmpty)
        XCTAssertEqual(ProductTakeover.readMarker(at: fixture.support.appendingPathComponent("\(Self.site)/.carried-over-from"))?.origin,
                       Self.hosted)
        XCTAssertEqual(fixture.os.domains[Self.site]?[ProductTakeover.replacedKey] as? [String], [Self.hosted],
                       "remembered, so a core of it that launchd brings back is stopped at the next launch")
        XCTAssertTrue(FileManager.default.fileExists(atPath: sitePointer.path), "this build's own pointer stays")
        let groups = try XCTUnwrap((try json(claude)["hooks"] as? [String: Any])?["PreToolUse"] as? [[String: Any]])
        let commands = groups.flatMap { ($0["hooks"] as? [[String: Any]] ?? []).compactMap { $0["command"] as? String } }
        XCTAssertEqual(commands, [siteHook, "echo mine"])
        XCTAssertEqual(try json(claude)["model"] as? String, "opus")
        XCTAssertNil(try json(codex)["hooks"], "a file left with none of its hooks has none")
    }

    func testThisBuildsOwnDataAndCoreAreNeverDisplacedByAnInPlaceReplace() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        fixture.os.loaded.insert("\(Self.site).core.session")
        try fixture.data(for: Self.hosted)
        let own = try fixture.data(for: Self.site)

        XCTAssertEqual(siteTakeover(fixture, launchedAt: Date(timeIntervalSince1970: 1_800_000_000)).run(), [Self.hosted])

        XCTAssertEqual(fixture.os.events, ["bootout \(Self.hosted).core"],
                       "only the replaced product's label is stopped; nothing moves")
        XCTAssertTrue(fixture.os.loaded.contains("\(Self.site).core.session"), "this build's own core keeps running")
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("store.json"), encoding: .utf8), Self.site)
        XCTAssertEqual(ProductTakeover.readMarker(at: own.appendingPathComponent(ProductTakeover.dataMarkerName))?.origin, "kept")
        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                       Self.hosted, "the replaced product's data stays whole where it is")
        XCTAssertFalse(try FileManager.default.contentsOfDirectory(atPath: fixture.support.path).contains { $0.contains("before-takeover") })
        XCTAssertNil(fixture.os.domains[Self.site]?[ProductTakeover.inPlacePendingKey])
    }

    func testAKeptDecisionStandsEvenWithAnInPlaceCore() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        let own = try fixture.data(for: Self.site)
        try Data("kept\n".utf8).write(to: own.appendingPathComponent(ProductTakeover.dataMarkerName))
        // Left by a build that still moved data aside.
        fixture.os.domains[Self.site] = [ProductTakeover.inPlacePendingKey: [Self.hosted]]

        siteTakeover(fixture).run()

        XCTAssertEqual(fixture.os.events, ["bootout \(Self.hosted).core"])
        XCTAssertEqual(ProductTakeover.readMarker(at: own.appendingPathComponent(ProductTakeover.dataMarkerName))?.origin, "kept")
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("store.json"), encoding: .utf8), Self.site)
        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                       Self.hosted)
        XCTAssertNil(fixture.os.domains[Self.site]?[ProductTakeover.inPlacePendingKey], "a decided carry is pending no longer")
    }

    func testAKeptDecisionStandsWithoutAnInPlaceCore() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        try fixture.data(for: Self.hosted)
        let own = try fixture.data(for: Self.site)
        try Data("kept\n".utf8).write(to: own.appendingPathComponent(ProductTakeover.dataMarkerName))

        siteTakeover(fixture).carryData(from: [Self.hosted])

        XCTAssertEqual(fixture.os.events, [])
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("store.json"), encoding: .utf8), Self.site)
    }

    func testAReplacedProductThatStartedAtLoginAsksThisAppToOpenAtLogin() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        fixture.os.domains[Self.hosted] = ["\(Self.hosted).core.startsAtLogin": true, "theme": "dark"]
        fixture.os.domains[Self.site] = ["\(Self.site).core.startsAtLogin": false]

        siteTakeover(fixture).run()

        let ours = try XCTUnwrap(fixture.os.domains[Self.site])
        XCTAssertEqual(ours[ProductTakeover.opensAtLoginKey] as? Bool, true)
        XCTAssertEqual(ours["theme"] as? String, "dark")
        XCTAssertNil(fixture.os.domains[Self.hosted], "the replaced product's settings, its login key included, are cleared")
    }

    func testTheLoginChoiceCarriesOnceEvenWhenThisAppKeepsItsData() throws {
        // Side by side, as on ar-lap: Agent Relay in Applications, the site
        // build elsewhere with data of its own, so its data is kept.
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        try fixture.app(named: "Agent Relay Hosted", id: Self.hosted)
        fixture.os.loaded = ["\(Self.hosted).core"]
        try fixture.data(for: Self.hosted)
        try fixture.data(for: Self.site)
        fixture.os.domains[Self.hosted] = ["\(Self.hosted).core.startsAtLogin": true]

        XCTAssertEqual(siteTakeover(fixture).run(), [Self.hosted])

        XCTAssertEqual(fixture.os.domains[Self.site]?[ProductTakeover.opensAtLoginKey] as? Bool, true)
        XCTAssertNotNil(fixture.os.domains[Self.hosted], "its settings stay with the data it kept")

        // The app took the choice; the person turns it off; a core of the
        // replaced product that comes back does not turn it on again.
        fixture.os.domains[Self.site]?[ProductTakeover.opensAtLoginKey] = nil
        fixture.os.loaded = ["\(Self.hosted).core"]
        siteTakeover(fixture).run()
        XCTAssertNil(fixture.os.domains[Self.site]?[ProductTakeover.opensAtLoginKey])
    }

    func testOwnDataIsStillKeptWhenTheOtherProductWasNotReplacedInPlace() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        try fixture.data(for: Self.hosted)
        try fixture.data(for: Self.site)
        let takeover = siteTakeover(fixture)

        takeover.carryData(from: [Self.hosted])

        XCTAssertEqual(ProductTakeover.readMarker(at: fixture.support.appendingPathComponent("\(Self.site)/.carried-over-from"))?.origin,
                       "kept")
        XCTAssertEqual(fixture.os.events, [])
    }

    func testARepeatLaunchStopsAReturningCoreWithoutMovingDataAgain() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        siteTakeover(fixture).run()
        fixture.os.events = []
        runInPlace(fixture)

        XCTAssertEqual(siteTakeover(fixture).run(), [Self.hosted])

        XCTAssertEqual(fixture.os.events, ["bootout \(Self.hosted).core"])
    }

    func testAFailedInPlaceCarryLeavesBothAloneAndALaterLaunchFinishesIt() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        fixture.os.moveFailures = [Self.hosted]

        siteTakeover(fixture).run()

        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                       Self.hosted, "the replaced product's data is untouched")
        XCTAssertFalse(FileManager.default.fileExists(
            atPath: fixture.support.appendingPathComponent("\(Self.hosted)/\(ProductTakeover.dataMarkerName)").path),
                       "the replaced product's directory is left as it was")
        XCTAssertFalse(FileManager.default.fileExists(atPath: fixture.support.appendingPathComponent(Self.site).path))

        // Its core is gone now, so launchd no longer shows the replace; the
        // product is remembered as replaced, so its data still follows.
        XCTAssertFalse(fixture.os.loaded.contains("\(Self.hosted).core"))
        fixture.os.moveFailures = []
        fixture.os.events = []
        siteTakeover(fixture).run()

        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.site)/store.json"), encoding: .utf8),
                       Self.hosted, "the replace is finished")
    }

    func testAnUnreadableOrRefilledDirectoryIsNeverRemoved() throws {
        for refilled in [false, true] {
            let fixture = try ProductTakeoverTests.Fixture()
            defer { fixture.remove() }
            runInPlace(fixture)
            try fixture.data(for: Self.hosted)
            // An empty directory of this build's, which the carry replaces.
            let own = fixture.support.appendingPathComponent(Self.site, isDirectory: true)
            try FileManager.default.createDirectory(at: own, withIntermediateDirectories: true)
            if refilled {
                // Written between the listing and the removal.
                fixture.os.afterListing = { directory in
                    try? Data("fresh".utf8).write(to: directory.appendingPathComponent("fresh.json"))
                }
            } else {
                fixture.os.listingFails = true
            }

            siteTakeover(fixture).run()

            XCTAssertTrue(fixture.os.events.contains("remove-empty \(Self.site)"))
            XCTAssertTrue(FileManager.default.fileExists(atPath: own.path), "the directory is not removed")
            if refilled {
                XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("fresh.json"), encoding: .utf8), "fresh")
            }
            XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.hosted)/store.json"), encoding: .utf8),
                           Self.hosted, "the replaced product's data stays where it is")
        }
    }

    func testOnlyAnEmptyDirectoryIsRemoved() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("remove-empty-\(UUID())", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let finder = root.appendingPathComponent("finder", isDirectory: true)
        try FileManager.default.createDirectory(at: finder, withIntermediateDirectories: true)
        try Data().write(to: finder.appendingPathComponent(".DS_Store"))
        try ProductTakeover.removeEmptyDirectory(finder)
        XCTAssertFalse(FileManager.default.fileExists(atPath: finder.path))

        let full = root.appendingPathComponent("full", isDirectory: true)
        try FileManager.default.createDirectory(at: full.appendingPathComponent("nested"), withIntermediateDirectories: true)
        XCTAssertThrowsError(try ProductTakeover.removeEmptyDirectory(full))
        XCTAssertThrowsError(try ProductTakeover.removeEmptyDirectory(full, listing: { _ in [] }),
                             "rmdir refuses what the listing missed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: full.appendingPathComponent("nested").path))
        XCTAssertThrowsError(try ProductTakeover.removeEmptyDirectory(full, listing: { _ in throw CocoaError(.fileReadNoPermission) }))
    }

    func testTheCarriedDirectoryArrivesWithItsMarker() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        try fixture.data(for: Self.hosted)
        let marker = fixture.support.appendingPathComponent("\(Self.site)/\(ProductTakeover.dataMarkerName)")
        var markedOnArrival: Bool?
        // What an interruption right after the move would leave behind.
        fixture.os.afterMove = { from, _ in
            guard from.lastPathComponent == Self.hosted else { return }
            markedOnArrival = (try? String(contentsOf: marker, encoding: .utf8))?.contains(Self.hosted)
        }

        siteTakeover(fixture).run()

        XCTAssertEqual(markedOnArrival, true, "the marker moves with the directory, not after it")
    }

    func testARestartRightAfterTheMoveFinishesTheSettings() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        // What a launch interrupted right after the move leaves: the
        // directory carried with its marker, the replace still pending, the
        // replaced product's core gone and its settings not merged yet.
        let own = try fixture.data(for: Self.site)
        try Data(Self.hosted.utf8).write(to: own.appendingPathComponent("store.json"))
        try Data(ProductTakeover.markerText(origin: Self.hosted, pending: [Self.hosted]).utf8)
            .write(to: own.appendingPathComponent(ProductTakeover.dataMarkerName))
        fixture.os.domains[Self.site] = [ProductTakeover.replacedKey: [Self.hosted],
                                         ProductTakeover.inPlacePendingKey: [Self.hosted]]
        fixture.os.domains[Self.hosted] = ["hiddenSessions.v1": ["a"]]

        siteTakeover(fixture).run()

        let ours = try XCTUnwrap(fixture.os.domains[Self.site])
        XCTAssertEqual(ours["hiddenSessions.v1"] as? [String], ["a"], "the settings follow at the restart")
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("store.json"), encoding: .utf8), Self.hosted)
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent(ProductTakeover.dataMarkerName), encoding: .utf8),
                       "\(Self.hosted)\n", "nothing is left pending")
        XCTAssertNil(ours[ProductTakeover.inPlacePendingKey])
    }

    func testAnUnreadableMarkerStopsTheCarryBeforeAnythingMoves() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        let theirs = try fixture.data(for: Self.hosted)
        try fixture.data(for: Self.site)
        let marker = theirs.appendingPathComponent(ProductTakeover.dataMarkerName)
        try Data("\(Self.hosted)\n".utf8).write(to: marker)
        try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: marker.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: marker.path) }

        siteTakeover(fixture, launchedAt: Date(timeIntervalSince1970: 1_800_000_000)).run()

        XCTAssertFalse(fixture.os.events.contains { $0.hasPrefix("move ") }, "nothing moves: \(fixture.os.events)")
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: marker.path)
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "\(Self.hosted)\n", "the marker it could not read is kept")
        XCTAssertEqual(try String(contentsOf: fixture.support.appendingPathComponent("\(Self.site)/store.json"), encoding: .utf8), Self.site)
        XCTAssertEqual(fixture.os.domains[Self.site]?[ProductTakeover.inPlacePendingKey] as? [String], [Self.hosted],
                       "a later launch tries again")
    }

    func testAMarkerThatCannotBeWrittenStopsTheCarryBeforeTheDataMoves() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        let theirs = try fixture.data(for: Self.hosted)
        // The replaced product's directory takes no new file.
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: theirs.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: theirs.path) }

        siteTakeover(fixture, launchedAt: Date(timeIntervalSince1970: 1_800_000_000)).run()

        XCTAssertFalse(fixture.os.events.contains("move \(Self.hosted) \(Self.site)"), "nothing moves without its marker")
        XCTAssertFalse(FileManager.default.fileExists(atPath: fixture.support.appendingPathComponent(Self.site).path))
        XCTAssertEqual(try String(contentsOf: theirs.appendingPathComponent("store.json"), encoding: .utf8), Self.hosted)
        XCTAssertFalse(FileManager.default.fileExists(atPath: theirs.appendingPathComponent(ProductTakeover.dataMarkerName).path))
    }

    func testAFailureBeforeTheMarkerIsWrittenLeavesTheirMarkerAlone() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        let theirs = try fixture.data(for: Self.hosted)
        let marker = theirs.appendingPathComponent(ProductTakeover.dataMarkerName)
        try Data("theirs\n".utf8).write(to: marker)
        // This build's empty directory is written to between its listing
        // and its removal, so the carry stops before it writes any marker.
        let own = fixture.support.appendingPathComponent(Self.site, isDirectory: true)
        try FileManager.default.createDirectory(at: own, withIntermediateDirectories: true)
        fixture.os.afterListing = { directory in
            try? Data("fresh".utf8).write(to: directory.appendingPathComponent("fresh.json"))
        }

        siteTakeover(fixture).run()

        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "theirs\n")
        XCTAssertEqual(try String(contentsOf: own.appendingPathComponent("fresh.json"), encoding: .utf8), "fresh")
    }

    func testAMarkerSomeoneElseWroteIsNotRolledBack() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        let theirs = try fixture.data(for: Self.hosted)
        let marker = theirs.appendingPathComponent(ProductTakeover.dataMarkerName)
        try Data("theirs\n".utf8).write(to: marker)
        fixture.os.moveFailures = [Self.hosted]
        // Another writer replaces the marker after this attempt wrote it.
        fixture.os.beforeMove = { from, _ in
            guard from.lastPathComponent == Self.hosted else { return }
            try? Data("newer\n".utf8).write(to: marker)
        }

        siteTakeover(fixture).run()

        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "newer\n", "only this attempt's own marker is undone")
    }

    func testAFailedMoveUndoesOnlyItsOwnMarker() throws {
        let fixture = try ProductTakeoverTests.Fixture()
        defer { fixture.remove() }
        runInPlace(fixture)
        let theirs = try fixture.data(for: Self.hosted)
        let marker = theirs.appendingPathComponent(ProductTakeover.dataMarkerName)
        try Data("theirs\n".utf8).write(to: marker)
        fixture.os.moveFailures = [Self.hosted]

        siteTakeover(fixture).run()

        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), "theirs\n", "their marker is put back as it was")
        XCTAssertTrue(fixture.os.events.contains("move \(Self.hosted) \(Self.site)"), "the move was tried")
    }

    func testRetiringAgentRelaysHooksLeavesAnotherVariantsAlone() throws {
        let support = URL(fileURLWithPath: "/Users/me/Library/Application Support")
        let alpha = "'/Applications/Agent Relay Alpha.app/Contents/Helpers/Agent Relay Alpha Helper'"
        let ours = "'/Applications/Agent Relay.app/Contents/Helpers/Agent Relay Helper'"
        let foreign: [String: Any] = ["hooks": [
            "Stop": [["hooks": [["type": "command", "command": "\(alpha) alpha-custom-hook"]]]],
            "SessionStart": [["hooks": [["type": "command", "command": "\(alpha) codex-stop-hook"]]]]
        ]]

        let (kept, removed) = try XCTUnwrap(ProductTakeover.removingHooks(of: Self.hosted, from: foreign, support: support, bundles: Self.bundles))

        XCTAssertEqual(removed, 0)
        XCTAssertEqual(NSDictionary(dictionary: kept), NSDictionary(dictionary: foreign), "every group is unchanged")

        let mixed: [String: Any] = ["hooks": [
            "Stop": [["hooks": [["type": "command", "command": "\(ours) codex-stop-hook"],
                                ["type": "command", "command": "\(alpha) alpha-custom-hook"]]]]
        ]]
        let (left, taken) = try XCTUnwrap(ProductTakeover.removingHooks(of: Self.hosted, from: mixed, support: support, bundles: Self.bundles))
        XCTAssertEqual(taken, 1, "the retired build's own supported hook is taken out")
        let stop = try XCTUnwrap((left["hooks"] as? [String: Any])?["Stop"] as? [[String: Any]])
        XCTAssertEqual((stop.first?["hooks"] as? [[String: Any]])?.compactMap { $0["command"] as? String },
                       ["\(alpha) alpha-custom-hook"])
    }

    func testHooksAreMatchedToTheBuildTheyRunAs() {
        let support = URL(fileURLWithPath: "/Users/me/Library/Application Support")
        func hook(_ command: String) -> [String: Any] { ["type": "command", "command": command] }
        let app = "'/Applications/Agent Relay.app/Contents/Helpers/Agent Relay Helper'"
        XCTAssertTrue(ProductTakeover.isHook(of: Self.hosted, hook("\(app) codex-stop-hook"), support: support, bundles: Self.bundles))
        XCTAssertTrue(ProductTakeover.isHook(of: Self.hosted, hook("\(app) claude-attestation-hook --server agent-relay"),
                                             support: support, bundles: Self.bundles))
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("\(app) codex-stop-hook --profile=app"), support: support, bundles: Self.bundles))
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("\(app) codex-stop-hook --dev"), support: support, bundles: Self.bundles))
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("/usr/local/bin/other codex-stop-hook"), support: support, bundles: Self.bundles))
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("'/Applications/Other.app/Contents/Helpers/Other Helper' codex-stop-hook"),
                                              support: support, bundles: Self.bundles), "another app's helper is never Agent Relay's")
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("'/Applications/Agent Relay.app/Contents/Helpers/notify' codex-stop-hook"),
                                              support: support, bundles: Self.bundles), "only an Agent Relay helper")
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("'/Applications/Other.app/Contents/Helpers/Agent Relay Helper' codex-stop-hook"),
                                              support: support, bundles: Self.bundles), "a helper of that name in another app is not Agent Relay's")
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("\(app) unrelated-operation"), support: support, bundles: Self.bundles),
                       "only Agent Relay's hook commands")
        let backup = "'/Applications/Agent Relay Backup.app/Contents/Helpers/Agent Relay Helper'"
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("\(backup) codex-stop-hook"), support: support, bundles: Self.bundles),
                       "a copy of Agent Relay kept elsewhere is not the replaced product")
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, hook("\(app) codex-stop-hook"), support: support, bundles: []),
                       "with no bundle known for the product, every hook stays")
        XCTAssertTrue(ProductTakeover.isHook(of: Self.site, hook("\(app) codex-stop-hook --profile=app"), support: support, bundles: Self.bundles))
        XCTAssertTrue(ProductTakeover.isHook(of: Self.site, hook("\(app) claude-attestation-hook --socket '\(support.path)/\(Self.site)/run/relay.sock'"),
                                             support: support, bundles: Self.bundles))
        XCTAssertFalse(ProductTakeover.isHook(of: Self.site, hook("\(app) codex-stop-hook --profile=alpha"), support: support, bundles: Self.bundles))
        let exec: [String: Any] = ["command": "C:\\Agent Relay.app\\Contents\\Helpers\\x", "args": ["codex-stop-hook"]]
        XCTAssertFalse(ProductTakeover.isHook(of: Self.hosted, exec, support: support, bundles: Self.bundles), "no macOS helper path")
    }

    func testPointerNamesFollowAgentRelayNode() {
        XCTAssertEqual(ProductTakeover.relaySocketPointerName(of: Self.hosted), "relay-socket")
        XCTAssertEqual(ProductTakeover.relaySocketPointerName(of: Self.site), "relay-socket.app")
        XCTAssertEqual(ProductTakeover.relaySocketPointerName(of: "com.agentrelay.desktop.alpha"), "relay-socket.alpha")
        XCTAssertNil(ProductTakeover.relaySocketPointerName(of: "com.agentrelay.desktop.dev"))
        XCTAssertNil(ProductTakeover.relaySocketPointerName(of: "com.example.relay"), "a hashed id is not guessed")
    }

    func testCoreLabelsAndJobPrograms() {
        XCTAssertEqual(ProductTakeover.product(ofCoreLabel: "com.agentrelay.desktop.core"), Self.hosted)
        XCTAssertEqual(ProductTakeover.product(ofCoreLabel: "com.agentrelay.desktop.app.core.session"), Self.site)
        XCTAssertEqual(ProductTakeover.product(ofCoreLabel: "com.agentrelay.desktop.core.local"), Self.hosted)
        XCTAssertNil(ProductTakeover.product(ofCoreLabel: "com.agentrelay.ipad.bridge"))
        XCTAssertEqual(ProductTakeover.jobProgram("\tpath = /a.plist\n\tstate = running\n\n\tprogram = /A.app/x\n"), "/A.app/x")
        XCTAssertEqual(ProductTakeover.jobProgram("\tpath = /A.app/Contents/Library/LaunchAgents/x.plist\n"),
                       "/A.app/Contents/Library/LaunchAgents/x.plist")
    }
}
