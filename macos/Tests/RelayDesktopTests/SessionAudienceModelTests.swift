import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// The "Who can read" section's model and the audience labels against a fake
/// core: it reads the shown session's audience, makes one change at a time,
/// keeps the audience shown when a change fails, drops answers for a session
/// shown before, and keeps the session's label current.
/// `gtk/src/models/session_audience.rs` and the GTK suite's
/// `session_audience` cases cover GTK the same way.
@MainActor
final class SessionAudienceModelTests: XCTestCase {
    private func audience(private isPrivate: Bool, version: Int = 1) -> [String: Any] {
        [
            "version": version, "private": isPrivate,
            "summary": isPrivate ? "Private: only you and your agents can read this session." : "Shared with Design and Finn.",
            "label": isPrivate ? "Private" : "Shared with Design +1",
            "team_sync": false,
            "people": isPrivate ? [] : [["user_id": "u-finn", "label": "Finn", "email": "finn@example.com", "member": true]],
            "policy_readers": false,
            "can_make_private": !isPrivate, "can_share_workspace": false, "can_edit_people": true,
        ]
    }

    func testReadsTheSessionAndMakesItPrivate() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.audience") { _ in ["ok": true, "audience": self.audience(private: false)] }
        core.on("sessions.audience.change") { params in
            ["ok": true, "audience": self.audience(private: params["action"] as? String == "make_private")]
        }
        let labels = SessionAudienceLabelStore()
        let model = SessionAudienceModel(client: CoreClient(socketPath: core.path), labels: labels)
        await model.show("s-1", identity: "me")
        guard case .shown(let shared, nil, false) = model.section else { return XCTFail("\(model.section)") }
        XCTAssertEqual(shared.people.map(\.label), ["Finn"])
        XCTAssertTrue(shared.canMakePrivate)
        XCTAssertEqual(labels.label("s-1", identity: "me"), "Shared with Design +1")
        XCTAssertEqual(labels.revision("s-1"), 0, "a read changes nothing the chips show")

        let made = await model.perform(.makePrivate)
        XCTAssertTrue(made)
        guard case .shown(let now, nil, false) = model.section else { return XCTFail("\(model.section)") }
        XCTAssertTrue(now.private)
        let sent = core.calls.filter { $0.method == "sessions.audience.change" }.map(\.params)
        XCTAssertEqual(sent.map { $0["action"] as? String }, ["make_private"])
        XCTAssertEqual(sent.last?["session_id"] as? String, "s-1")
        XCTAssertEqual(labels.label("s-1", identity: "me"), "Private")
        XCTAssertEqual(labels.revision("s-1"), 1, "the group chips read again")
    }

    func testAFailedChangeKeepsTheAudienceAndSaysWhy() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.audience") { _ in ["ok": true, "audience": self.audience(private: false)] }
        core.on("sessions.audience.change") { _ in
            ["ok": false, "code": "unknown_member", "message": "No one in this workspace has that email."]
        }
        let model = SessionAudienceModel(client: CoreClient(socketPath: core.path))
        await model.show("s-1")
        let made = await model.perform(.addPerson, email: "x@example.com")
        XCTAssertFalse(made)
        guard case .shown(let kept, let note, false) = model.section else { return XCTFail("\(model.section)") }
        XCTAssertEqual(kept.people.map(\.userId), ["u-finn"])
        XCTAssertEqual(note, "No one in this workspace has that email.")
        let sent = core.calls.filter { $0.method == "sessions.audience.change" }.map(\.params)
        XCTAssertEqual(sent.last?["email"] as? String, "x@example.com")
    }

    func testSomeoneElsesSessionIsReadOnlyAndAnUnmanagedServerHidesTheSection() async {
        let core = FakeCore()
        defer { core.stop() }
        let code = Locked("not_owner")
        core.on("sessions.audience") { _ in ["ok": false, "code": code.value, "message": "\(code.value) words"] }
        let labels = SessionAudienceLabelStore()
        let model = SessionAudienceModel(client: CoreClient(socketPath: core.path), labels: labels)
        await model.show("s-1")
        XCTAssertEqual(model.section, .readOnly("not_owner words"))
        XCTAssertNil(labels.label("s-1", identity: ""), "no label for someone else's session")
        let made = await model.perform(.makePrivate)
        XCTAssertFalse(made, "nothing is offered on a read-only section")

        code.value = "not_configured"
        await model.show("s-2")
        XCTAssertEqual(model.section, .hidden)
        code.value = "unavailable"
        await model.show("s-3")
        XCTAssertEqual(model.section, .failed("unavailable words"))
    }

    func testAnOlderCoreWithoutTheAudienceHidesTheSection() async {
        let core = FakeCore()
        defer { core.stop() }
        let model = SessionAudienceModel(client: CoreClient(socketPath: core.path))
        await model.show("s-1")
        XCTAssertEqual(model.section, .hidden)
        await model.show(nil)
        XCTAssertEqual(model.section, .hidden)
    }

    func testAnAnswerForASessionShownBeforeIsDropped() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.audience") { params in
            if params["session_id"] as? String == "s-1" { Thread.sleep(forTimeInterval: 0.3) }
            return ["ok": true, "audience": self.audience(private: params["session_id"] as? String == "s-2")]
        }
        let model = SessionAudienceModel(client: CoreClient(socketPath: core.path))
        let first = Task { await model.show("s-1") }
        try? await Task.sleep(nanoseconds: 50_000_000)
        await model.show("s-2")
        await first.value
        guard case .shown(let shown, _, _) = model.section else { return XCTFail("\(model.section)") }
        XCTAssertTrue(shown.private, "the second session's audience stays")
    }

    func testRowsAskForTheirLabelsOnceAndTogether() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("sessions.audience.labels") { _ in
            ["labels": [["session_id": "a", "label": "Shared with Design"], ["session_id": "b"]]]
        }
        let labels = SessionAudienceLabelStore()
        let client = CoreClient(socketPath: core.path)
        for id in ["a", "b", "c", "a"] { labels.request(id, identity: "me", client: client) }
        let labeled = await eventually { labels.label("a", identity: "me") != nil }
        XCTAssertTrue(labeled)
        XCTAssertEqual(labels.label("a", identity: "me"), "Shared with Design")
        XCTAssertNil(labels.label("b", identity: "me"))
        XCTAssertNil(labels.label("a", identity: "someone else"))
        let asked = core.calls.filter { $0.method == "sessions.audience.labels" }.map { $0.params["session_ids"] as? [String] }
        XCTAssertEqual(asked, [["a", "b", "c"]])
        // `c` was left out by an outage: it is asked for again; `a` and `b` are not.
        await labels.ask(["a", "b", "c"], identity: "me", client: client)
        let again = core.calls.filter { $0.method == "sessions.audience.labels" }.map { $0.params["session_ids"] as? [String] }
        XCTAssertEqual(again.last, ["c"])
    }

    func testTheLabelCacheStartsAgainForAnotherAccount() {
        var cache = SessionAudienceLabelCache()
        XCTAssertEqual(cache.wanted("me", ["a", "b", "a"]), ["a", "b"])
        XCTAssertEqual(cache.wanted("me", ["a"]), [])
        cache.answered("me", asked: ["a", "b"], SessionAudienceLabels(labels: [SessionAudienceLabel(label: "Private", sessionId: "a")]))
        XCTAssertEqual(cache.label("me", "a"), "Private")
        XCTAssertEqual(cache.wanted("me", ["a", "b"]), ["b"])
        cache.set("me", "a", "Shared with Design")
        XCTAssertEqual(cache.label("me", "a"), "Shared with Design")
        XCTAssertEqual(cache.wanted("you", ["a"]), ["a"])
        cache.answered("me", asked: ["a"], SessionAudienceLabels(labels: [SessionAudienceLabel(label: "Private", sessionId: "a")]))
        XCTAssertNil(cache.label("you", "a"), "a late answer for the account before is dropped")
        XCTAssertEqual(cache.wanted("you", (0..<70).map(String.init)).count, SessionAudienceLabelCache.batch)
    }

    func testSectionsFollowTheCoresAnswer() {
        let empty = SessionAudience(canEditPeople: true, canMakePrivate: false, canShareWorkspace: false, label: "Private",
                                    people: [], policyReaders: false, private: true, summary: "Private", version: 1)
        XCTAssertEqual(SessionAudienceSection.of(SessionAudienceAnswer(code: "not_found", ok: false), busy: false), .hidden)
        XCTAssertEqual(SessionAudienceSection.of(SessionAudienceAnswer(audience: empty, code: "changed", message: "Changed", ok: false), busy: true),
                       .shown(empty, note: "Changed", busy: true))
        XCTAssertEqual(SessionAudienceCopy.removeHelp("Finn"), "Stop sharing with Finn")
    }
}

/// A value the fake core's handler thread and the test share.
private final class Locked<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value
    init(_ value: Value) { stored = value }
    var value: Value {
        get { lock.withLock { stored } }
        set { lock.withLock { stored = newValue } }
    }
}
