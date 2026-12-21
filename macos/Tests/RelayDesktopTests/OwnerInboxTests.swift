import Foundation
import XCTest
@testable import RelayDesktop
@testable import RelayDesktopCore

/// Needs your input's rules (`OwnerInboxList`, `OwnerInboxModel`): the same
/// cases as `gtk/src/models/owner_inbox_tests.rs` and
/// `gtk/tests/linux_app_gtk/owner_inbox.rs`. Every item is synthetic.
@MainActor
final class OwnerInboxTests: XCTestCase {
    private static let qOld = "huq_normalold01"
    private static let qNew = "huq_blocking001"
    private static let pUrgent = "apq_urgent00001"

    private static func item(_ id: String, _ kind: OwnerInboxKind, _ severity: OwnerInboxSeverity,
                             _ at: String) -> OwnerInboxItem {
        OwnerInboxItem(alerted: false, createdAt: at, kind: kind,
                       question: kind == .question ? "Synthetic question?" : nil, requestId: id,
                       requesterName: "builder", severity: severity)
    }

    func testRequestedAtUsesLocalDateAndTimeForBothKinds() throws {
        let zone = try XCTUnwrap(TimeZone(secondsFromGMT: 7200))
        for (kind, at) in [(OwnerInboxKind.question, "2026-12-31T23:09:00.100Z"),
                           (.approval, "2027-01-01T02:09:00+03:00")] {
            let request = Self.item("request", kind, .normal, at)
            XCTAssertEqual(OwnerInbox.requestedAt(request, timeZone: zone), "Jan 1 2027, 01:09")
        }
        XCTAssertNil(OwnerInbox.requestedAt(Self.item("invalid", .approval, .normal, "invalid")))
    }

    private static func mixed() -> [OwnerInboxItem] {
        [item(qOld, .question, .normal, "2026-12-01T00:00:00Z"),
         item(pUrgent, .approval, .urgent, "2026-12-01T00:00:02Z"),
         item(qNew, .question, .blocking, "2026-12-01T00:00:05Z")]
    }

    private static func state(_ items: [OwnerInboxItem], _ revision: Int, signedIn: Bool = true,
                              status: String = "ready") -> OwnerInboxState {
        OwnerInboxState(count: items.count, items: items, notificationStatus: "ready", revision: revision,
                        signedIn: signedIn, status: status, truncated: false, withdrawn: [])
    }

    private func ids(_ list: OwnerInboxList) -> [String] { list.shown.map(\.requestId) }

    func testApprovalReviewPreservesExactActionsAndBindsItsSnapshot() throws {
        let action: JSONValue = .object(["summary": .string("Publish change"), "command": .string("git push origin test"), "conditions": .object(["head_sha": .string(String(repeating: "0", count: 40))])])
        let item = OwnerInboxItem(actions: [action], alerted: false, createdAt: "2026-12-01T00:00:00Z", expiresAt: "2026-12-02T00:00:00Z", kind: .approval, requestId: Self.pUrgent, severity: .urgent)
        let review = OwnerApprovalReview(item: item, decision: .approve, identity: "site|owner|workspace")
        let formatter = ISO8601DateFormatter()
        let before = try XCTUnwrap(formatter.date(from: "2026-12-01T12:00:00Z"))
        let after = try XCTUnwrap(formatter.date(from: "2026-12-03T00:00:00Z"))
        XCTAssertTrue(review.canConfirm(current: item, identity: review.identity, now: before))
        let notified = OwnerInboxItem(actions: item.actions, alerted: true, createdAt: item.createdAt,
            expiresAt: item.expiresAt, kind: item.kind, requestId: item.requestId, severity: item.severity)
        XCTAssertTrue(review.canConfirm(current: notified, identity: review.identity, now: before), "Notification delivery does not change reviewed actions")
        let changed = OwnerInboxItem(actions: [.string("Changed action")], alerted: true, createdAt: item.createdAt,
            expiresAt: item.expiresAt, kind: item.kind, requestId: item.requestId, severity: item.severity)
        XCTAssertFalse(review.canConfirm(current: changed, identity: review.identity, now: before))
        XCTAssertFalse(review.canConfirm(current: item, identity: "another-site|owner|workspace", now: before))
        XCTAssertFalse(review.canConfirm(current: nil, identity: review.identity, now: before))
        XCTAssertFalse(review.canConfirm(current: item, identity: review.identity, now: after))
        let details = OwnerApprovalReview.actionDetails(action)
        XCTAssertTrue(details.contains("git push origin test") && details.contains("head_sha"))
    }

    func testMostSevereFirstThenOldestAndTheFilterPicksAKind() {
        var list = OwnerInboxList()
        XCTAssertTrue(list.apply(Self.state(Self.mixed(), 1)))
        XCTAssertEqual(list.count, 3)
        XCTAssertEqual(ids(list), [Self.qNew, Self.pUrgent, Self.qOld])
        list.filter = .questions
        XCTAssertEqual(ids(list), [Self.qNew, Self.qOld])
        list.filter = .approvals
        XCTAssertEqual(ids(list), [Self.pUrgent])
        // The same revision changes nothing.
        XCTAssertFalse(list.apply(Self.state(Self.mixed(), 1)))
    }

    func testSigningOutClearsTheListAndCount() {
        var list = OwnerInboxList()
        list.apply(Self.state(Self.mixed(), 1))
        list.openItem(Self.qNew)
        XCTAssertTrue(list.apply(Self.state([], 0, signedIn: false, status: "signed_out")))
        XCTAssertEqual(list.count, 0)
        XCTAssertTrue(list.shown.isEmpty)
        XCTAssertNil(list.open)
    }

    func testALateListingCannotRestoreADecidedRequest() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let item = Self.item(Self.pUrgent, .approval, .urgent, "2026-12-01T00:00:00Z")
        func wire(_ state: OwnerInboxState) throws -> [String: Any] {
            try XCTUnwrap(try JSONSerialization.jsonObject(with: JSONEncoder().encode(state)) as? [String: Any])
        }
        let listed = try wire(Self.state([item], 1))
        let settled = try wire(Self.state([], 2))
        core.on("owner_inbox.status") { _ in listed }
        let model = OwnerInboxModel(client: CoreClient(socketPath: core.path))
        await model.refresh()
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("owner_inbox.status") { _ in release.wait(); return listed }
        let late = Task { await model.refresh() }
        defer { late.cancel() }
        let waiting = await eventually { core.callCount("owner_inbox.status") == 2 }
        XCTAssertTrue(waiting)
        core.on("owner_inbox.decide") { _ in ["status": "approved", "state": settled] }
        await model.decide(item.requestId, .approve)
        XCTAssertEqual(model.count, 0)
        release.signal()
        await late.value
        XCTAssertEqual(model.count, 0)
        XCTAssertTrue(model.list.items.isEmpty)
        XCTAssertEqual(core.callCount("owner_inbox.decide"), 1)
        core.stop()
        let replacement = FakeCore(path: core.path, pid: core.pid + 1)
        defer { replacement.stop() }
        let restarted = try wire(Self.state([item], 0))
        replacement.on("owner_inbox.status") { _ in restarted }
        await model.refresh()
        XCTAssertEqual(model.count, 1, "The same model accepts revision zero after its core socket restarts")
        XCTAssertEqual(replacement.callCount("owner_inbox.status"), 1)
        model.toggle(item.requestId)
        replacement.on("owner_inbox.decide") { _ in ["status": "denied", "state": settled] }
        await model.decide(item.requestId, .deny)
        XCTAssertEqual(model.count, 0)
        XCTAssertEqual(replacement.callCount("owner_inbox.decide"), 1)
    }

    func testAnItemAnsweredElsewhereLeavesAndCloses() {
        var list = OwnerInboxList()
        list.apply(Self.state(Self.mixed(), 1))
        XCTAssertTrue(list.openItem(Self.qOld))
        list.apply(Self.state(Self.mixed().filter { $0.requestId != Self.qOld }, 2))
        XCTAssertNil(list.open)
        XCTAssertEqual(list.count, 2)
    }

    func testConflictsAndGoneLeaveButExpiredSaysSo() {
        var list = OwnerInboxList()
        list.apply(Self.state(Self.mixed(), 1))
        let answered = CoreError(kind: "conflict", message: "This question was already answered differently.")
        XCTAssertEqual(list.failed(Self.qOld, answered), .leave)
        XCTAssertNil(list.notice)
        let gone = CoreError(kind: "not_found", message: "This question is no longer waiting for you.")
        XCTAssertEqual(list.failed(Self.pUrgent, gone), .leave)
        let expired = CoreError(kind: "conflict", message: OwnerInbox.expiredMessage)
        XCTAssertEqual(list.failed(Self.qNew, expired), .expired)
        XCTAssertEqual(list.notice, OwnerInboxCopy.expired)
        XCTAssertTrue(list.shown.isEmpty)
        XCTAssertEqual(list.count, 0)
        let busy = CoreError(kind: "rate_limited", message: "Try again in a moment.")
        XCTAssertEqual(list.failed(Self.qNew, busy), .failed("Try again in a moment."))
    }

    func testANotificationOpensItsItemOnceListed() {
        XCTAssertEqual(OwnerInbox.linkItem(OwnerInbox.link + Self.pUrgent), Self.pUrgent)
        for bad in ["https://example.com", "agent-relay-owner-inbox:", "agent-relay-owner-inbox:huq_../x",
                    "agent-relay-owner-inbox:xyz_abcdefgh"] {
            XCTAssertNil(OwnerInbox.linkItem(bad), bad)
        }
        var list = OwnerInboxList()
        list.filter = .questions
        list.wanted = Self.pUrgent
        list.apply(Self.state(Self.mixed(), 1))
        XCTAssertEqual(list.open, Self.pUrgent)
        XCTAssertEqual(list.filter, .all)
        XCTAssertNil(list.wanted)
    }

    func testExpiryIsOptionalAndAnswersAreBounded() throws {
        let now = try XCTUnwrap(ISO8601DateFormatter().date(from: "2026-12-02T00:00:00Z"))
        let held = Self.item(Self.pUrgent, .approval, .urgent, "2026-12-01T00:00:00Z")
        XCTAssertFalse(OwnerInbox.isExpired(held, now: now))
        func expiring(_ at: String) -> OwnerInboxItem {
            OwnerInboxItem(alerted: false, createdAt: held.createdAt, expiresAt: at, kind: .approval,
                           requestId: held.requestId, severity: .urgent)
        }
        XCTAssertTrue(OwnerInbox.isExpired(expiring("2026-12-01T12:00:00Z"), now: now))
        XCTAssertFalse(OwnerInbox.isExpired(expiring("2026-12-03T00:00:00Z"), now: now))
        XCTAssertTrue(OwnerInbox.answerOK("yes"))
        XCTAssertFalse(OwnerInbox.answerOK("   "))
        XCTAssertFalse(OwnerInbox.answerOK(String(repeating: "x", count: OwnerInbox.maxAnswer + 1)))
        XCTAssertEqual(OwnerInbox.actionText(.string("deploy")), "deploy")
        XCTAssertEqual(OwnerInbox.actionText(.object(["summary": .string("Push main")])), "Push main")
    }

    // MARK: Through the core

    private static func listing(_ items: [OwnerInboxItem], _ revision: Int) -> [String: Any] {
        ["signed_in": true, "count": items.count, "truncated": false, "revision": revision, "status": "ready",
         "notification_status": "ready", "withdrawn": [String](),
         "items": items.map { item -> [String: Any] in
             var row: [String: Any] = ["kind": item.kind.rawValue, "request_id": item.requestId,
                                       "severity": item.severity.rawValue, "requester_name": item.requesterName ?? "",
                                       "actions": [Any](), "created_at": item.createdAt, "alerted": false]
             if let question = item.question { row["question"] = question }
             if !item.choices.isEmpty {
                 row["choices"] = item.choices.map { ["id": $0.id, "label": $0.label] }
                 row["multi_select"] = item.multiSelect
                 row["allow_other"] = item.allowOther
             }
             return row
         }]
    }

    /// An answer goes with the item's id and the item leaves; an expired one
    /// says so, leaves, and the list is read again; a decision answered
    /// elsewhere just leaves; clearing drops everything.
    func testAnswersAndDecisionsGoThroughTheCore() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let lock = NSLock()
        var held = Self.mixed()
        var revision = 1
        core.on("owner_inbox.status") { _ in lock.withLock { Self.listing(held, revision) } }
        core.on("owner_inbox.answer") { params in
            lock.withLock {
                held.removeAll { $0.requestId == params["request_id"] as? String }
                revision += 1
                return Self.listing(held, revision)
            }
        }
        let inbox = OwnerInboxModel(client: CoreClient(socketPath: core.path))
        await inbox.refresh()
        XCTAssertEqual(inbox.count, 3)

        inbox.toggle(Self.qOld)
        inbox.answer = "Use the test branch."
        await inbox.sendAnswer(Self.qOld)
        let sent = try XCTUnwrap(core.lastParams("owner_inbox.answer"))
        XCTAssertEqual(sent["request_id"] as? String, Self.qOld)
        XCTAssertEqual(sent["answer"] as? String, "Use the test branch.")
        XCTAssertEqual(inbox.count, 2)
        XCTAssertEqual(inbox.answer, "")
        XCTAssertNil(inbox.list.open)

        core.on("owner_inbox.answer") { _ in throw FakeCore.Failure(kind: "conflict", message: OwnerInbox.expiredMessage) }
        lock.withLock { held.removeAll { $0.requestId == Self.qNew }; revision += 1 }
        let reads = core.callCount("owner_inbox.status")
        inbox.toggle(Self.qNew)
        inbox.answer = "Too late."
        await inbox.sendAnswer(Self.qNew)
        XCTAssertEqual(inbox.list.notice, OwnerInboxCopy.expired)
        XCTAssertGreaterThan(core.callCount("owner_inbox.status"), reads)
        XCTAssertEqual(inbox.list.shown.map(\.requestId), [Self.pUrgent])

        core.on("owner_inbox.decide") { _ in throw FakeCore.Failure(kind: "conflict", message: "Someone already decided this.") }
        await inbox.decide(Self.pUrgent, .approve)
        XCTAssertEqual(core.lastParams("owner_inbox.decide")?["decision"] as? String, "approve")
        XCTAssertEqual(inbox.count, 0)

        inbox.clear()
        XCTAssertEqual(inbox.count, 0)
        XCTAssertTrue(inbox.list.shown.isEmpty)
        XCTAssertEqual(inbox.list.status, "")
    }

    func testANotificationLinkOpensTheItemAndAnyOtherLinkDoesNot() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 1) }
        let inbox = OwnerInboxModel(client: CoreClient(socketPath: core.path))
        XCTAssertFalse(inbox.open(link: "https://example.com"))
        XCTAssertTrue(inbox.open(link: OwnerInbox.link + Self.pUrgent))
        XCTAssertNil(inbox.list.open, "not listed yet")
        await inbox.refresh()
        XCTAssertEqual(inbox.list.open, Self.pUrgent)
    }

    func testALateAnswerKeepsTheDraftForTheNewlyOpenedQuestion() async {
        let core = FakeCore()
        defer { core.stop() }
        let release = DispatchSemaphore(value: 0)
        defer { release.signal() }
        core.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 1) }
        core.on("owner_inbox.answer") { _ in
            release.wait()
            return Self.listing(Self.mixed().filter { $0.requestId != Self.qOld }, 2)
        }
        let inbox = OwnerInboxModel(client: CoreClient(socketPath: core.path))
        await inbox.refresh()
        inbox.toggle(Self.qOld)
        inbox.answer = "The first answer"
        let pending = Task { await inbox.sendAnswer(Self.qOld) }
        let sent = await eventually { core.callCount("owner_inbox.answer") == 1 }
        XCTAssertTrue(sent)
        inbox.toggle(Self.qNew)
        inbox.answer = "The next draft"
        release.signal()
        await pending.value

        XCTAssertEqual(inbox.list.open, Self.qNew)
        XCTAssertEqual(inbox.answer, "The next draft")
    }

    func testAppModelClearsItsInboxOnWorkspaceAndPersonChangesAndSignOut() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 1) }
        core.setStatus(FakeCore.snapshot(revision: 2, account: FakeCore.signedIn))
        let app = appModel(for: core)
        await app.bootstrapIfNeeded()
        defer { app.shutdown() }
        let attached = await eventually { app.phase == .attached }
        XCTAssertTrue(attached)

        var account = FakeCore.signedIn
        account["workspace_id"] = "d43b2327-58fd-4cf1-a6bd-15cf1d6db3c0"
        let changes: [[String: Any]] = [
            account,
            account.merging(["person": ["id": "user_2", "name": "Grace"]]) { _, new in new },
            ["state": "signed_out"],
        ]
        for (index, next) in changes.enumerated() {
            await app.ownerInbox.refresh()
            XCTAssertEqual(app.ownerInbox.count, 3)
            app.ownerInbox.toggle(Self.qOld)
            app.ownerInbox.answer = "A private draft"
            let revision = index + 3
            core.setStatus(FakeCore.snapshot(revision: revision, account: next))
            let received = await eventually { app.core?.revision == revision }
            XCTAssertTrue(received)
            XCTAssertEqual(app.ownerInbox.count, 0)
            XCTAssertNil(app.ownerInbox.list.open)
            XCTAssertTrue(app.ownerInbox.answer.isEmpty)
        }
    }

    func testAppModelKeepsItsOwnerAndDraftWhileItsCoreRestarts() async {
        let first = FakeCore()
        defer { first.stop() }
        first.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 99) }
        first.setStatus(FakeCore.snapshot(revision: 9, account: FakeCore.signedIn))
        let app = appModel(for: first)
        await app.bootstrapIfNeeded()
        defer { app.shutdown() }
        let attached = await eventually { app.isCoreConnected && app.phase == .attached }
        XCTAssertTrue(attached)
        // The window's navigation normally polls the inbox. This model-only
        // fixture has no mounted view, so load it before opening the draft.
        await app.ownerInbox.refresh()
        XCTAssertEqual(app.ownerInbox.count, 3)
        app.ownerInbox.toggle(Self.qOld)
        XCTAssertEqual(app.ownerInbox.list.open, Self.qOld)
        app.ownerInbox.answer = "Keep the same owner's draft"
        let identity = app.readIdentity
        first.stop()
        let next = FakeCore(path: first.path, pid: first.pid + 1)
        defer { next.stop() }
        next.on("owner_inbox.status") { _ in Self.listing([Self.mixed()[0]], 0) }
        next.setStatus(FakeCore.snapshot(revision: 0, account: FakeCore.signedIn, pid: next.pid))
        let reconnected = await eventually { app.isCoreConnected && app.core?.daemon.pid == next.pid }
        XCTAssertTrue(reconnected)
        await app.ownerInbox.refresh()
        XCTAssertEqual(app.readIdentity, identity)
        XCTAssertEqual(app.ownerInbox.count, 1)
        XCTAssertEqual(app.ownerInbox.list.open, Self.qOld)
        XCTAssertEqual(app.ownerInbox.answer, "Keep the same owner's draft")
        XCTAssertGreaterThan(next.callCount("owner_inbox.status"), 0)
    }

    func testAppModelOpensTheNotifiedItemAndTheRequestersChat() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 1) }
        core.on("roster.list") { _ in
            var agent = AppModelTests.rosterAgent("live")
            agent["name"] = "builder"
            agent["address"] = "builder@box"
            return ["agents": [agent], "fetched_at_ms": 1, "unread_statuses": []]
        }
        core.setStatus(FakeCore.snapshot(revision: 2, account: FakeCore.signedIn))
        let app = appModel(for: core)
        var openedWindows: [String] = []
        app.registerOpenWindow { openedWindows.append($0) }
        // A notification can launch the app before the first status snapshot.
        XCTAssertTrue(app.openOwnerInboxLink(OwnerInbox.link + Self.qNew))
        XCTAssertEqual(app.page, .ownerInbox)
        XCTAssertEqual(openedWindows, [AppInfo.mainWindowID])
        XCTAssertEqual(core.callCount("owner_inbox.status"), 0)
        await app.bootstrapIfNeeded()
        defer { app.shutdown() }
        let attached = await eventually { app.phase == .attached }
        XCTAssertTrue(attached)
        await app.relay.refresh(.roster)
        let rosterLoaded = await eventually { app.relay.roster.contains { $0.name == "builder" } }
        XCTAssertTrue(rosterLoaded)

        let opened = await eventually { app.ownerInbox.list.open == Self.qNew }
        XCTAssertTrue(opened)

        app.openOwnerInboxSession("BuILDER")
        XCTAssertEqual(app.page, .chat)
        XCTAssertEqual(app.selectedChatAgent, .elsewhere("builder@box"))
    }

    func testAppModelDiscardsALaunchNotificationWhenSignedOut() async {
        let core = FakeCore()
        defer { core.stop() }
        core.on("owner_inbox.status") { _ in Self.listing(Self.mixed(), 1) }
        let app = appModel(for: core)
        XCTAssertTrue(app.openOwnerInboxLink(OwnerInbox.link + Self.qNew))
        await app.bootstrapIfNeeded()
        defer { app.shutdown() }
        let signedOut = await eventually { app.core?.account.state == .signedOut }
        XCTAssertTrue(signedOut)
        XCTAssertNil(app.ownerInbox.list.wanted)
        XCTAssertEqual(core.callCount("owner_inbox.status"), 0)
    }

    private func appModel(for core: FakeCore) -> AppModel {
        AppModel(client: CoreClient(socketPath: core.path), service: FakeService(status: .enabled),
                 bundledCoreVersion: "1.0.0", manageSystemServices: false,
                 defaults: UserDefaults(suiteName: "owner-inbox-test-\(UUID())")!)
    }
}

extension OwnerInboxTests {
    func testEarlierQuestionsFoldByAgentAndSeverityWithoutSettling() {
        func question(_ id: String, _ agent: String, _ second: Int, _ severity: OwnerInboxSeverity = .blocking) -> OwnerInboxItem {
            OwnerInboxItem(alerted: false, createdAt: "2026-12-01T00:00:0\(second)Z", kind: .question,
                           question: "Synthetic question?", requestId: id, requesterAgentId: agent, severity: severity)
        }
        var list = OwnerInboxList()
        let approval = Self.item(Self.pUrgent, .approval, .urgent, "2026-12-01T00:00:02Z")
        list.apply(Self.state([question("old", "a", 1), question("new", "a", 5), question("other", "b", 2),
                               question("normal", "a", 0, .normal), approval], 1))
        XCTAssertEqual(list.count, 5)
        XCTAssertEqual(list.shown.map(\.requestId), ["other", "new", Self.pUrgent, "normal"])
        XCTAssertEqual(list.earlierCount, 1)
        list.filter = .approvals
        XCTAssertEqual(list.earlierCount, 0)
        XCTAssertEqual(list.shown, [approval])
        list.filter = .questions
        list.showEarlier = true
        XCTAssertEqual(list.shown.count, 4)
        list.showEarlier = false
        XCTAssertTrue(list.openItem("old"))
        XCTAssertEqual(list.shown.count, 4)
        list.open = nil
        list.settle("new")
        XCTAssertTrue(list.shown.contains { $0.requestId == "old" })
    }

    // MARK: Choices

    private static func asking(_ choices: [(String, String)], multi: Bool = false, other: Bool = false,
                               id: String = "huq_choices001") -> OwnerInboxItem {
        OwnerInboxItem(alerted: false, allowOther: other,
                       choices: choices.map { OwnerInboxChoice(id: $0.0, label: $0.1) },
                       createdAt: "2026-12-21T10:00:00Z", kind: .question, multiSelect: multi,
                       question: "Synthetic question?", requestId: id, requesterName: "builder", severity: .urgent)
    }

    func testOnlyAnExactYesNoIdPairGetsYesAndNo() {
        for (a, b) in [("yes", "no"), ("no", "yes"), ("approve", "deny"), ("deny", "allow"), ("YES", "No")] {
            guard case .yesNo(let yes, let no) = OwnerInbox.answerStyle(Self.asking([(a, "First"), (b, "Second")])) else {
                return XCTFail("\(a)/\(b) is yes/no")
            }
            XCTAssertTrue(["yes", "approve", "allow"].contains(yes.id.lowercased()))
            XCTAssertTrue(["no", "deny"].contains(no.id.lowercased()))
        }
        for choices in [[("a", "Yes"), ("b", "No")], [("yes", "Yes"), ("maybe", "Maybe")],
                        [("approve", "Approve"), ("no", "No")], [("yes", "Yes"), ("no", "No"), ("later", "Later")]] {
            XCTAssertEqual(OwnerInbox.answerStyle(Self.asking(choices)), .pick)
        }
        XCTAssertEqual(OwnerInbox.answerStyle(Self.asking([("yes", "Yes"), ("no", "No")], multi: true)), .tick)
        XCTAssertEqual(OwnerInbox.answerStyle(Self.asking([])), .text)
    }

    func testTheSourceLineNamesTheHarnessAndAShortSession() throws {
        let json = #"{"kind":"question","request_id":"huq_choices001","severity":"normal","created_at":"2026-12-21T10:00:00Z","alerted":false,"source":{"harness":"codex","session_id":"019b2f4e-77aa-4c1d","tool":"request_user_input","cwd_label":"relay-app"}}"#
        let item = try JSONDecoder().decode(OwnerInboxItem.self, from: Data(json.utf8))
        XCTAssertEqual(OwnerInbox.sourceLine(item), "Codex · session 019b2f4e… · request_user_input · relay-app")
        XCTAssertEqual(item.choices, [])
        XCTAssertFalse(item.multiSelect)
        XCTAssertFalse(item.allowOther)
        XCTAssertNil(OwnerInbox.sourceLine(Self.asking([])))
        XCTAssertEqual(OwnerInbox.harnessName("some-new-cli"), "some-new-cli")
    }

    func testChoicesAreSentAsIdsThroughTheCore() async throws {
        let core = FakeCore()
        defer { core.stop() }
        let lock = NSLock()
        let yesNo = Self.asking([("yes", "Yes"), ("no", "No")], id: "huq_yesno00001")
        let several = Self.asking([("lint", "Lint"), ("test", "Test"), ("docs", "Docs")], multi: true, other: true,
                                  id: "huq_several0001")
        var held = [yesNo, several]
        var revision = 1
        core.on("owner_inbox.status") { _ in lock.withLock { Self.listing(held, revision) } }
        core.on("owner_inbox.answer") { params in
            lock.withLock {
                held.removeAll { $0.requestId == params["request_id"] as? String }
                revision += 1
                return Self.listing(held, revision)
            }
        }
        let inbox = OwnerInboxModel(client: CoreClient(socketPath: core.path))
        await inbox.refresh()
        XCTAssertEqual(inbox.list.item(yesNo.requestId)?.choices.map(\.id), ["yes", "no"])

        await inbox.answerChoice(yesNo.requestId, "no")
        var sent = try XCTUnwrap(core.lastParams("owner_inbox.answer"))
        XCTAssertEqual(sent["request_id"] as? String, yesNo.requestId)
        XCTAssertEqual(sent["choice_ids"] as? [String], ["no"])
        XCTAssertTrue(sent["answer"] == nil || sent["answer"] is NSNull)
        XCTAssertEqual(inbox.count, 1)

        inbox.toggle(several.requestId)
        inbox.toggleChoice("docs")
        inbox.toggleChoice("lint")
        inbox.answer = "typed but not sent with the choices"
        await inbox.submitChoices(several.requestId)
        sent = try XCTUnwrap(core.lastParams("owner_inbox.answer"))
        XCTAssertEqual(sent["choice_ids"] as? [String], ["docs", "lint"])
        XCTAssertTrue(sent["answer"] == nil || sent["answer"] is NSNull)
        XCTAssertEqual(inbox.count, 0)
        XCTAssertTrue(inbox.list.picked.isEmpty)
    }

}
