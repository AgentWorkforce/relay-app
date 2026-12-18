import XCTest
@testable import AgentRelayiPad

/// The thread rules of relay #2463 v1, without a client.
final class DMThreadsTests: XCTestCase {
    private let me = "unit-thread-person"
    private var savedName: String?

    override func setUp() {
        savedName = UserDefaults.standard.string(forKey: "relay.mobileName")
        UserDefaults.standard.set(me, forKey: "relay.mobileName")
    }

    override func tearDown() {
        if let savedName { UserDefaults.standard.set(savedName, forKey: "relay.mobileName") }
        else { UserDefaults.standard.removeObject(forKey: "relay.mobileName") }
    }

    private func message(_ id: String, from sender: String, at minute: Int, thread: String? = nil, replyTo: String? = nil,
                         replyCount: Int? = nil, lastReplyMinute: Int? = nil) -> RelayMessage {
        var row: JSONObject = ["id": id, "agent_name": sender, "text": "Invented \(id)",
                               "created_at": String(format: "2026-11-01T10:%02d:00.000Z", minute),
                               "thread_id": thread ?? NSNull(), "reply_to_message_id": replyTo ?? NSNull()]
        if let replyCount { row["reply_count"] = replyCount }
        if let lastReplyMinute { row["last_reply_at"] = String(format: "2026-11-01T10:%02d:00.000Z", lastReplyMinute) }
        return RelayMessage(row, index: 0)
    }

    private func date(_ minute: Int) -> Date {
        DMThreadDates.parse(String(format: "2026-11-01T10:%02d:00.000Z", minute))!
    }

    // MARK: Root normalization

    func testTheRootIsTheExplicitThreadThenTheParentsThreadThenTheParent() {
        XCTAssertEqual(DMThreads.canonicalRoot(explicitThreadID: "r1", parentID: "p", parentThreadID: "r2"), "r1")
        XCTAssertEqual(DMThreads.canonicalRoot(parentID: "p", parentThreadID: "r2"), "r2", "A reply to a reply keeps the root")
        XCTAssertEqual(DMThreads.canonicalRoot(parentID: "p", parentThreadID: nil), "p", "A reply to a root starts its thread")
        XCTAssertEqual(DMThreads.canonicalRoot(explicitThreadID: "", parentID: "p", parentThreadID: ""), "p")
    }

    func testPayloadFields() {
        let reply = DMThreadFields(["id": "m2", "thread_id": "m1", "reply_to_message_id": "m1"])
        XCTAssertEqual(reply.threadID, "m1")
        XCTAssertEqual(reply.replyToMessageID, "m1")
        let root = DMThreadFields(["id": "m1", "thread_id": NSNull(), "reply_count": 3, "last_reply_at": "2026-11-01T10:05:00Z"])
        XCTAssertNil(root.threadID)
        XCTAssertEqual(root.replyCount, 3)
        XCTAssertEqual(root.lastReplyAt, date(5))
        XCTAssertNil(DMThreadFields(["id": "m1", "thread_id": "m1"]).threadID, "A message is never its own root")
        XCTAssertEqual(DMThreadFields(["id": "m3", "reply_to": "m2"]).replyToMessageID, "m2")
        XCTAssertNil(DMThreadFields(["id": "m1"]).replyCount, "No count when the server sends none")
    }

    // MARK: The main list

    func testTheMainListLeavesOutThreadRepliesOnly() {
        let history = [
            message("skip-root", from: "skip", at: 0, replyCount: 1, lastReplyMinute: 2),
            message("skip-reply", from: me, at: 2, thread: "skip-root", replyTo: "skip-root"),
            message("lead-root", from: "layered-lead", at: 3),
            message("lead-reply", from: "layered-lead", at: 4, thread: "lead-root", replyTo: "lead-root"),
            // An answer-only reply (reply_to without thread_id) stays top level.
            message("answer", from: "skip", at: 5, replyTo: "lead-root"),
            message("top", from: me, at: 6),
        ]
        XCTAssertEqual(DMThreads.topLevel(history).map(\.id), ["skip-root", "lead-root", "answer", "top"])
    }

    // MARK: Root summaries

    func testSummariesOfSkipAndLayeredLeadRoots() {
        var index = DMThreadIndex()
        index.ingest([
            message("skip-root", from: "skip", at: 0, replyCount: 2, lastReplyMinute: 3),
            message("skip-reply-1", from: me, at: 2, thread: "skip-root", replyTo: "skip-root"),
            message("skip-reply-2", from: "skip", at: 3, thread: "skip-root", replyTo: "skip-reply-1"),
            message("lead-root", from: "layered-lead", at: 4),
            message("lead-reply", from: me, at: 5, thread: "lead-root", replyTo: "lead-root"),
            message("plain", from: me, at: 6),
        ])
        XCTAssertEqual(index.summary(for: "skip-root"),
                       DMThreadSummary(replyCount: 2, lastReplyAt: date(3), lastReplyMine: false))
        // No server count: the replies seen make it.
        XCTAssertEqual(index.summary(for: "lead-root"),
                       DMThreadSummary(replyCount: 1, lastReplyAt: date(5), lastReplyMine: true))
        XCTAssertNil(index.summary(for: "plain"), "A message without replies has no chip")
    }

    func testAReplyIsCountedOnceWhicheverWayItArrives() {
        var index = DMThreadIndex()
        let reply = message("r1", from: "skip", at: 1, thread: "root", replyTo: "root")
        index.ingest([message("root", from: "skip", at: 0, replyCount: 1, lastReplyMinute: 1), reply])
        index.note(reply: reply, root: "root")
        XCTAssertEqual(index.summary(for: "root")?.replyCount, 1)
        // A realtime reply the server count does not include yet.
        index.note(reply: message("r2", from: "skip", at: 2, thread: "root", replyTo: "r1"), root: "root")
        XCTAssertEqual(index.summary(for: "root"), DMThreadSummary(replyCount: 2, lastReplyAt: date(2), lastReplyMine: false))
    }

    func testAServerReplyNewerThanAnySeenIsNotTheirOwn() {
        var index = DMThreadIndex()
        index.ingest([message("root", from: me, at: 0, replyCount: 3, lastReplyMinute: 9),
                      message("r1", from: me, at: 1, thread: "root", replyTo: "root")])
        XCTAssertEqual(index.summary(for: "root"), DMThreadSummary(replyCount: 3, lastReplyAt: date(9), lastReplyMine: false))
    }

    // MARK: Per-thread read state

    func testUnreadIsPerRootAndCountsFromTheFirstSight() {
        var state = DMThreadReadState()
        let old = DMThreadSummary(replyCount: 2, lastReplyAt: date(1), lastReplyMine: false)
        XCTAssertFalse(state.isUnread(root: "a", conversationID: "dm", summary: old), "Nothing is unread before the first sight")
        state.noteConversationSeen("dm", at: date(5))
        XCTAssertFalse(state.isUnread(root: "a", conversationID: "dm", summary: old), "Replies before the first sight are read")
        let newer = DMThreadSummary(replyCount: 3, lastReplyAt: date(7), lastReplyMine: false)
        XCTAssertTrue(state.isUnread(root: "a", conversationID: "dm", summary: newer))
        XCTAssertTrue(state.isUnread(root: "b", conversationID: "dm", summary: newer))
        state.markRead(root: "a", through: date(7))
        XCTAssertFalse(state.isUnread(root: "a", conversationID: "dm", summary: newer), "Reading thread a clears only a")
        XCTAssertTrue(state.isUnread(root: "b", conversationID: "dm", summary: newer))
        let mine = DMThreadSummary(replyCount: 4, lastReplyAt: date(9), lastReplyMine: true)
        XCTAssertFalse(state.isUnread(root: "b", conversationID: "dm", summary: mine), "Your own reply is never unread")
        state.markRead(root: "a", through: date(3))
        XCTAssertEqual(state.readAt["a"], date(7), "A read cursor never moves back")
    }

    func testReadStateIsStoredPerWorkspaceAndPerson() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "dm-thread-tests"))
        defer { defaults.removePersistentDomain(forName: "dm-thread-tests") }
        let key = DMThreadReadState.storageKey(workspace: "w1", person: "p1")
        XCTAssertNotEqual(key, DMThreadReadState.storageKey(workspace: "w2", person: "p1"))
        XCTAssertNotEqual(key, DMThreadReadState.storageKey(workspace: "w1", person: "p2"))
        var state = DMThreadReadState()
        state.noteConversationSeen("dm", at: date(1))
        state.markRead(root: "a", through: date(4))
        // A time with a fraction of a millisecond survives exactly.
        state.markRead(root: "b", through: Date(timeIntervalSince1970: 1_797_000_000.123456))
        state.save(to: defaults, key: key)
        XCTAssertEqual(DMThreadReadState.load(from: defaults, key: key), state)
    }

    func testMergingKeepsTheNewerReadAndTheEarlierFirstSight() {
        var stored = DMThreadReadState()
        stored.noteConversationSeen("dm", at: date(2))
        stored.markRead(root: "a", through: date(8))
        var stale = DMThreadReadState()
        stale.noteConversationSeen("dm", at: date(1))
        stale.markRead(root: "a", through: date(3))
        stale.markRead(root: "b", through: date(4))
        stored.merge(stale)
        XCTAssertEqual(stored.readAt, ["a": date(8), "b": date(4)], "A stale copy never moves a read back")
        XCTAssertEqual(stored.baselines, ["dm": date(1)])
    }

    func testTheReadStateKeepsAtMostItsCapacity() {
        var state = DMThreadReadState()
        for index in 0...DMThreadReadState.capacity {
            state.markRead(root: "r\(index)", through: Date(timeIntervalSince1970: TimeInterval(index)))
        }
        XCTAssertEqual(state.readAt.count, DMThreadReadState.capacity)
        XCTAssertNil(state.readAt["r0"], "The oldest read is dropped")
        // The dropped thread does not come back as unread.
        state.noteConversationSeen("dm", at: Date(timeIntervalSince1970: -100))
        let summary = DMThreadSummary(replyCount: 1, lastReplyAt: Date(timeIntervalSince1970: 0), lastReplyMine: false)
        XCTAssertFalse(state.isUnread(root: "r0", conversationID: "dm", summary: summary))
        XCTAssertEqual(state.evictedThrough, Date(timeIntervalSince1970: 0))
    }

    func testAConversationIDThreadIsNormalizedToTopLevel() {
        let legacy = message("m1", from: "skip", at: 0, thread: "dm_skip")
        let reply = message("m2", from: "skip", at: 1, thread: "root", replyTo: "root")
        let normalized = DMThreads.normalized([legacy, reply], conversationID: "dm_skip")
        XCTAssertNil(normalized[0].thread.threadID)
        XCTAssertEqual(normalized[1].thread.threadID, "root")
        XCTAssertEqual(DMThreads.topLevel(normalized).map(\.id), ["m1"])
    }

    func testAConversationPreviewMarksAThreadReply() {
        func agent(lastThread: Any) -> RelayAgent {
            RelayAgent(conversation: ["id": "dm_skip",
                                      "participants": [["agent_name": me], ["agent_name": "skip"]],
                                      "last_message": ["id": "m9", "agent_name": "skip", "text": "Done", "thread_id": lastThread]])
        }
        XCTAssertEqual(agent(lastThread: "root").subtitle, "In thread: Done")
        XCTAssertEqual(agent(lastThread: NSNull()).subtitle, "Done")
        XCTAssertEqual(agent(lastThread: "dm_skip").subtitle, "Done", "A conversation ID is not a thread")
    }

    // MARK: Sending

    func testAReplyNamesTheRootAndTheImmediateParent() throws {
        let toRoot = try DMThreadReplyRequest.make(text: " On it ", root: "root", parent: "root", parentThreadID: nil).get()
        XCTAssertEqual(toRoot.path, "/messages/root/replies")
        XCTAssertEqual(toRoot.body as NSDictionary, ["text": "On it", "thread_id": "root", "reply_to": "root"])

        let nested = try DMThreadReplyRequest.make(text: "And this", root: "root", parent: "r2", parentThreadID: "root").get()
        XCTAssertEqual(nested.path, "/messages/r2/replies")
        XCTAssertEqual(nested.body as NSDictionary, ["text": "And this", "thread_id": "root", "reply_to": "r2"],
                       "A reply to a reply keeps the original root")
    }

    func testInconsistentRootAndParentAreRefused() {
        XCTAssertEqual(DMThreadReplyRequest.make(text: "x", root: "root", parent: "other", parentThreadID: "elsewhere"),
                       .failure(.parentOutsideThread))
        XCTAssertEqual(DMThreadReplyRequest.make(text: "x", root: "root", parent: "other", parentThreadID: nil),
                       .failure(.parentOutsideThread), "Another root is not in this thread")
        XCTAssertEqual(DMThreadReplyRequest.make(text: "  ", root: "root", parent: "root", parentThreadID: nil),
                       .failure(.emptyText))
    }

    func testAParentIDIsEscapedInThePath() throws {
        let request = try DMThreadReplyRequest.make(text: "x", root: "a/b", parent: "a/b", parentThreadID: nil).get()
        XCTAssertEqual(request.path, "/messages/a%2Fb/replies")
    }

    // MARK: The open thread

    func testTheOpenThreadOrdersRepliesAndIgnoresOtherRoots() {
        var thread = DMOpenThread(conversationID: "dm", agentID: "conversation:skip", rootID: "root")
        thread.merge([
            message("r2", from: "skip", at: 3, thread: "root", replyTo: "r1"),
            message("x1", from: "skip", at: 1, thread: "other", replyTo: "other"),
            message("r1", from: me, at: 2, thread: "root", replyTo: "root"),
            message("root", from: "skip", at: 0),
        ])
        XCTAssertEqual(thread.replies.map(\.id), ["r1", "r2"])
        thread.merge([message("r1", from: me, at: 2, thread: "root", replyTo: "root"),
                      message("r10", from: "skip", at: 3, thread: "root", replyTo: "root")])
        XCTAssertEqual(thread.replies.map(\.id), ["r1", "r2", "r10"], "Duplicates merge; equal times order by numeric ID")
        XCTAssertEqual(thread.newestReplyAt, date(3))
    }

    func testTheReplyTargetDefaultsToTheRoot() {
        var thread = DMOpenThread(conversationID: "dm", agentID: "a", rootID: "root",
                                  root: message("root", from: "skip", at: 0))
        thread.merge([message("r1", from: "skip", at: 1, thread: "root", replyTo: "root")])
        XCTAssertEqual(thread.replyTarget?.id, "root")
        thread.replyTargetID = "r1"
        XCTAssertEqual(thread.replyTarget?.id, "r1")
        thread.replyTargetID = "gone"
        XCTAssertEqual(thread.replyTarget?.id, "root")
    }

    // MARK: Realtime payloads

    func testARealtimeReplyPayload() {
        let event = DMThreadEvent(["conversation_id": "dm", "thread_id": "root", "message_id": "r3",
                                   "reply_to_message_id": "r2"])
        XCTAssertEqual(event, DMThreadEvent(conversationID: "dm", messageID: "r3", threadID: "root", replyToMessageID: "r2"))
        XCTAssertNil(DMThreadEvent(["conversation_id": "dm"]), "A top-level message is not a thread event")
        XCTAssertNil(DMThreadEvent(["conversation_id": "dm", "thread_id": "dm"]),
                     "A conversation ID is never a thread root")
        XCTAssertNil(DMThreadEvent(["thread_id": "root"]))
    }

    func testTheChipLabel() {
        let summary = DMThreadSummary(replyCount: 1, lastReplyAt: nil, lastReplyMine: false)
        XCTAssertEqual(DMThreadChip.label(summary, unread: true), "1 reply, unread")
        XCTAssertEqual(DMThreadChip.label(DMThreadSummary(replyCount: 3, lastReplyAt: nil, lastReplyMine: true), unread: false),
                       "3 replies")
    }
}
