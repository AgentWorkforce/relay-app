import AppKit
import Foundation
import SwiftUI
import Vision
@testable import RelayDesktop
import RelayDesktopCore
import XCTest

final class SessionAccessGroupsTests: XCTestCase {
    private let id = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10"
    private func group(_ name: String? = nil, state: String = "active") -> SessionAccessGroup {
        SessionAccessGroup(displayName: name, groupId: id, perm: "r", state: state)
    }

    func testChipsUseDisplayNamesAndFallBackToIDs() {
        XCTAssertEqual(SessionAccessGroups.chip(group("Research")), "shared with Research")
        XCTAssertEqual(SessionAccessGroups.chip(group()), "shared with \(id)")
        XCTAssertEqual(SessionAccessGroups.chip(group("  ")), "shared with \(id)")
        XCTAssertEqual(SessionAccessGroups.chip(group(), directory: [group("Research")]), "shared with Research")
        XCTAssertEqual(SessionAccessGroups.removeLabel("Research"), "Remove shared with Research")
    }

    func testPickerExcludesExistingAndInactiveGroups() {
        let retired = SessionAccessGroup(displayName: "Research", groupId: "old", perm: "r", state: "tombstoned")
        let directory = [group("Research"), retired]
        XCTAssertEqual(SessionAccessGroups.chip(retired), "shared with Research (retired)")
        XCTAssertEqual(SessionAccessGroups.removeLabel(SessionAccessGroups.name(retired)), "Remove shared with Research (retired)")
        XCTAssertEqual(SessionAccessGroups.available(directory, shared: []), [group("Research")])
        XCTAssertEqual(SessionAccessGroups.available(directory, shared: [group()]), [])
    }

    func testDuplicatePickerNamesIncludeIDs() {
        let other = SessionAccessGroup(displayName: "Research", groupId: "other", perm: "r", state: "active")
        XCTAssertEqual(SessionAccessGroups.pickerLabel(group("Research"), directory: [group("Research"), other]), "Research (\(id))")
        XCTAssertEqual(SessionAccessGroups.pickerLabel(group("Research"), directory: [group("Research")]), "Research")
    }

    func testAFailedAnswerKeepsTheChipsAndAnUnavailableListShowsNone() {
        let ok = SessionAccessGroupsAnswer(groups: [group("Research")], outcome: .ok)
        XCTAssertEqual(SessionAccessGroups.after(ok, removing: false), ok.groups)
        XCTAssertEqual(SessionAccessGroups.after(ok, removing: true), ok.groups)
        let unavailable = SessionAccessGroupsAnswer(groups: [], outcome: .unavailable)
        XCTAssertEqual(SessionAccessGroups.after(unavailable, removing: false), [])
        XCTAssertNil(SessionAccessGroups.after(unavailable, removing: true))
        let stale = SessionAccessGroupsAnswer(groups: [], message: "Groups are being updated. Try again shortly.", outcome: .failed)
        XCTAssertNil(SessionAccessGroups.after(stale, removing: false))
        XCTAssertNil(SessionAccessGroups.after(stale, removing: true))
    }

    func testOldCoreAnswersWithoutNamesStillDecode() throws {
        let answer = try JSONDecoder().decode(SessionAccessGroupsAnswer.self,
            from: Data("{\"outcome\":\"ok\",\"groups\":[{\"group_id\":\"\(id)\",\"perm\":\"r\",\"state\":\"active\"}]}".utf8))
        XCTAssertEqual(SessionAccessGroups.chip(answer.groups[0]), "shared with \(id)")
        let unknown = try JSONDecoder().decode(SessionAccessGroupsAnswer.self, from: Data(#"{"outcome":"later","groups":[]}"#.utf8))
        XCTAssertEqual(unknown.outcome, .unavailable)
    }

    func testGrantSendsIDAndSessionRatherThanDisplayName() throws {
        let params = SessionAccessGroupAddParams(groupId: id, sessionId: "session")
        let raw = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(params)) as? [String: String])
        XCTAssertEqual(raw, ["group_id": id, "session_id": "session"])
    }

    @MainActor
    func testNamedChipsAndPickerRenderAtBothWindowWidths() async throws {
        let temporary = ProcessInfo.processInfo.environment["TMPDIR"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory
        let socket = temporary.appendingPathComponent("chips-\(UUID().uuidString.prefix(8)).sock")
        let core = FakeCore(path: socket.path)
        defer { core.stop() }
        let groupID = id
        core.on("sessions.access_groups.list") { _ in
            ["outcome": "ok", "groups": [["group_id": groupID, "display_name": "Research", "perm": "r", "state": "active"]]]
        }
        core.on("sessions.access_groups.directory") { _ in
            ["outcome": "ok", "groups": [["group_id": groupID, "display_name": "Research", "perm": "r", "state": "active"]]]
        }
        let suite = "session-group-chips-\(UUID())"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                             manageSystemServices: false, defaults: defaults)
        for width in [900.0, 1200.0] {
            let before = core.callCount("sessions.access_groups.directory")
            let host = NSHostingView(rootView: SessionAccessGroupChips(sessionID: "reader")
                .environment(model).frame(width: 240, alignment: .leading)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(20).background(Color(nsColor: .windowBackgroundColor)))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 650),
                                  styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            host.frame = NSRect(x: 0, y: 0, width: width, height: 650)
            for _ in 0..<100 where core.callCount("sessions.access_groups.directory") == before {
                try await Task.sleep(for: .milliseconds(20))
            }
            XCTAssertGreaterThan(core.callCount("sessions.access_groups.directory"), before)
            try await Task.sleep(for: .milliseconds(150))
            host.layoutSubtreeIfNeeded()
            let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: bitmap)
            let request = VNRecognizeTextRequest()
            request.recognitionLevel = .accurate
            request.recognitionLanguages = ["en-US"]
            try VNImageRequestHandler(cgImage: XCTUnwrap(bitmap.cgImage), options: [:]).perform([request])
            let words = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
            XCTAssertTrue(words.contains { $0.contains("Research") }, "The chip renders its display name")
            XCTAssertTrue(words.contains { $0.contains("Add group") }, "The group picker is visible")
            if let folder = ProcessInfo.processInfo.environment["SESSION_GROUP_CHIPS_PREVIEW"] {
                try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
                try bitmap.representation(using: .png, properties: [:])?.write(to:
                    URL(fileURLWithPath: folder).appendingPathComponent("group-chips-\(Int(width)).png"))
            }
        }
    }


    func testADirectoryOutageSaysSoAndARefusalHidesThePicker() {
        XCTAssertEqual(SessionAccessGroups.directoryFailure(nil), SessionAccessGroups.directoryFailed)
        let outage = SessionAccessGroupsAnswer(groups: [], message: "Couldn't load groups to add. Try again.", outcome: .failed)
        XCTAssertEqual(SessionAccessGroups.directoryFailure(outage), "Couldn't load groups to add. Try again.")
        XCTAssertNil(SessionAccessGroups.directoryFailure(SessionAccessGroupsAnswer(groups: [], outcome: .unavailable)))
        XCTAssertNil(SessionAccessGroups.directoryFailure(SessionAccessGroupsAnswer(groups: [], outcome: .ok)))
    }
}
