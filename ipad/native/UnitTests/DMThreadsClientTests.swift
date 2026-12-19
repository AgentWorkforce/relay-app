import XCTest
@testable import AgentRelayiPad

private let me = "unit-thread-person"
private let workspace = "unit-thread-workspace"

/// Drives RelayClient's DM threads against an in-memory Relaycast with two
/// persistent agents: `skip` and `layered-lead`. No account, token or network.
@MainActor
final class DMThreadsClientTests: XCTestCase {

    private final class FakeRelay {
        /// Every message of each DM, oldest first.
        var history: [String: [JSONObject]] = [:]
        var posts: [(path: String, body: JSONObject)] = []
        /// The POST answer leaves the thread fields null, as a minimal server might.
        var nullThreadFieldsInAnswer = false
        /// The POST answer's thread_id, overriding the stored one.
        var answerThreadID: String?
        var threadReads: [String] = []
        var sent = 0

        static func row(_ id: String, from sender: String, minute: Int, thread: String? = nil,
                        replyTo: String? = nil) -> JSONObject {
            ["id": id, "agent_name": sender, "agent_id": "a_\(sender)", "text": "Invented \(id)",
             "created_at": String(format: "2026-11-01T10:%02d:00.000Z", minute),
             "thread_id": thread ?? NSNull(), "reply_to_message_id": replyTo ?? NSNull()]
        }

        init() {
            history = [
                "dm_skip": [
                    Self.row("skip-root", from: "skip", minute: 0),
                    Self.row("skip-r1", from: me, minute: 1, thread: "skip-root", replyTo: "skip-root"),
                    Self.row("skip-r2", from: "skip", minute: 2, thread: "skip-root", replyTo: "skip-r1"),
                    Self.row("skip-top", from: me, minute: 3),
                ],
                "dm_lead": [
                    Self.row("lead-root", from: "layered-lead", minute: 4),
                    Self.row("lead-r1", from: "layered-lead", minute: 5, thread: "lead-root", replyTo: "lead-root"),
                    Self.row("lead-top", from: me, minute: 6),
                ],
            ]
        }

        func summarized(_ rows: [JSONObject]) -> [JSONObject] {
            rows.map { row in
                guard row["thread_id"] is NSNull, let id = row["id"] as? String else { return row }
                let replies = rows.filter { $0["thread_id"] as? String == id }
                var root = row
                root["reply_count"] = replies.count
                root["last_reply_at"] = replies.compactMap { $0["created_at"] as? String }.max() ?? NSNull()
                if let override = summaryOverride[id] {
                    root["reply_count"] = override.count
                    root["last_reply_at"] = override.lastAt
                }
                return root
            }
        }

        /// DM history pages read, as their query strings.
        var historyQueries: [String] = []
        /// Older DM history pages fail, as an outage or rate limit would.
        var olderPagesFail = false
        /// Thread reads of these roots fail.
        var failingThreadReads: Set<String> = []
        /// Root summaries the server reports beyond the replies it serves.
        var summaryOverride: [String: (count: Int, lastAt: String)] = [:]
        /// Thread reads show the server's read cursor (relaycast #772).
        var cursorAdvertised = false
        /// The caller's cursor per root, as thread reads report it.
        var serverLastRead: [String: String] = [:]
        /// Cursor POSTs, as `conversation/root>message_id`.
        var cursorPosts: [String] = []
        /// The answer to cursor POSTs: a refusal, or success when nil.
        var cursorRefusal: RelayAPIError?
        /// Sent replies' IDs are this plus a count. IDs order as snowflakes do
        /// (shorter is older), so a longer prefix makes sends newer than the seed.
        var sentPrefix = "sent-"

        /// 2026-11-01T11:00Z plus `seconds`: after the seed messages.
        static func stamp(_ seconds: Int) -> String {
            Date.ISO8601FormatStyle(includingFractionalSeconds: true)
                .format(Date(timeIntervalSince1970: 1_793_530_800 + TimeInterval(seconds)))
        }

        /// The value of `name` in the path's query, if any.
        static func query(_ path: String, _ name: String) -> String? {
            URLComponents(string: "https://fake" + path)?.queryItems?.first { $0.name == name }?.value
        }

        func conversation(holding id: String) -> String? {
            history.first { $0.value.contains { $0["id"] as? String == id } }?.key
        }

        func respond(_ path: String, _ method: String, _ body: JSONObject?) -> Any? {
            if path == "/dm/conversations" {
                return [("dm_skip", "skip"), ("dm_lead", "layered-lead")].map { id, peer in
                    ["id": id, "participants": [["agent_name": me, "agent_id": "a_me"], ["agent_name": peer, "agent_id": "a_\(peer)"]],
                     "last_message": history[id]!.last!] as JSONObject
                }
            }
            for id in ["dm_skip", "dm_lead"] where path.hasPrefix("/dm/\(id)/messages") {
                // Newest first; `before` and `after` are exclusive message IDs.
                historyQueries.append(URLComponents(string: "https://fake" + path)?.query ?? "")
                // No answer: the request goes on to the network, which a
                // client without a messaging token refuses (it throws).
                if olderPagesFail, Self.query(path, "before") != nil { return nil }
                var rows = Array(summarized(history[id]!).reversed())
                if let before = Self.query(path, "before"), let index = rows.firstIndex(where: { $0["id"] as? String == before }) {
                    rows = Array(rows[(index + 1)...])
                }
                if let after = Self.query(path, "after"), let index = rows.firstIndex(where: { $0["id"] as? String == after }) {
                    rows = Array(rows[..<index])
                }
                let limit = Self.query(path, "limit").flatMap(Int.init) ?? 50
                return Array(rows.prefix(min(max(limit, 1), 100)))
            }
            if method == "GET", path.hasPrefix("/messages/"), path.contains("/replies") {
                let root = String(path.dropFirst("/messages/".count).prefix { $0 != "/" })
                threadReads.append(root)
                if failingThreadReads.contains(root) { return nil }
                guard let conversation = conversation(holding: root) else { return nil }
                let rows = history[conversation]!
                var parent = summarized(rows).first { $0["id"] as? String == root }!
                if cursorAdvertised {
                    parent["unread_reply_count"] = 0
                    parent["last_read_reply_id"] = serverLastRead[root] ?? NSNull()
                }
                // Oldest first; `after` is an exclusive message ID.
                var replies = rows.filter { $0["thread_id"] as? String == root }
                if let after = Self.query(path, "after"), let index = replies.firstIndex(where: { $0["id"] as? String == after }) {
                    replies = Array(replies[(index + 1)...])
                }
                let limit = Self.query(path, "limit").flatMap(Int.init) ?? 50
                return ["parent": parent, "replies": Array(replies.prefix(min(max(limit, 1), 100)))] as JSONObject
            }
            if method == "POST", path.hasPrefix("/messages/"), path.hasSuffix("/replies") {
                let parent = String(path.dropFirst("/messages/".count).dropLast("/replies".count))
                posts.append((path, body ?? [:]))
                guard let conversation = conversation(holding: parent),
                      let parentRow = history[conversation]!.first(where: { $0["id"] as? String == parent }) else { return nil }
                sent += 1
                // A thread ID equal to the conversation is not a thread.
                let parentThread = parentRow["thread_id"] as? String
                let root = parentThread == conversation ? parent : parentThread ?? parent
                var reply = Self.row("\(sentPrefix)\(sent)", from: me, minute: 30 + sent, thread: root, replyTo: parent)
                reply["text"] = body?["text"]
                history[conversation]!.append(reply)
                if let answerThreadID {
                    var answer = reply
                    answer["thread_id"] = answerThreadID
                    return answer
                }
                if nullThreadFieldsInAnswer {
                    var answer = reply
                    answer["thread_id"] = NSNull()
                    answer["reply_to_message_id"] = NSNull()
                    return answer
                }
                return reply
            }
            if method == "POST", path.hasPrefix("/dm/"), path.hasSuffix("/read"), path.contains("/threads/") {
                let parts = path.split(separator: "/")
                cursorPosts.append("\(parts[1])/\(parts[3])>\(body?["message_id"] as? String ?? "-")")
                if let cursorRefusal { return cursorRefusal }
                if let id = body?["message_id"] as? String { serverLastRead[String(parts[3])] = id }
                return JSONObject()
            }
            if path.hasPrefix("/agents?") || path == "/agents" {
                let now = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date())
                return ["skip", "layered-lead"].map { ["name": $0, "status": "active", "last_seen": now] as JSONObject }
            }
            if path == "/inbox" {
                return ["unread_channels": [JSONObject](), "mentions": [JSONObject](), "unread_dms": [JSONObject](),
                        "recent_reactions": [JSONObject]()] as JSONObject
            }
            if path == "/nodes" || path == "/channels" || path.hasSuffix("/readers") { return [JSONObject]() }
            return JSONObject()
        }
    }

    private var server = FakeRelay()
    private var savedName: String?
    private var client: RelayClient!
    private var readKey: String { DMThreadReadState.storageKey(workspace: workspace, person: me) }

    override func setUp() async throws {
        savedName = UserDefaults.standard.string(forKey: "relay.mobileName")
        UserDefaults.standard.set(me, forKey: "relay.mobileName")
        UserDefaults.standard.removeObject(forKey: readKey + ".read")
        UserDefaults.standard.removeObject(forKey: readKey + ".baseline")
        UserDefaults.standard.removeObject(forKey: readKey + ".evicted")
        server = FakeRelay()
        let server = server
        RelayUITestFixture.unitTestResponder = { server.respond($0, $1, $2) }
        client = RelayClient()
        client.paired = true
        client.cloudWorkspaceID = workspace
        client.isAppActive = { true }
    }

    override func tearDown() async throws {
        RelayUITestFixture.unitTestResponder = nil
        client = nil
        UserDefaults.standard.removeObject(forKey: readKey + ".read")
        UserDefaults.standard.removeObject(forKey: readKey + ".baseline")
        UserDefaults.standard.removeObject(forKey: readKey + ".evicted")
        if let savedName { UserDefaults.standard.set(savedName, forKey: "relay.mobileName") }
        else { UserDefaults.standard.removeObject(forKey: "relay.mobileName") }
    }

    private func open(_ peer: String) async throws -> RelayAgent {
        await client.refresh()
        let agent = try XCTUnwrap(client.conversations.first { $0.name == peer }, "No conversation with \(peer)")
        client.selectConversation(agent)
        await client.loadHistory(for: agent)
        return agent
    }

    private func message(_ id: String) throws -> RelayMessage {
        try XCTUnwrap(client.messages.first { $0.id == id } ?? client.historyMessages.first { $0.id == id })
    }

    func testASkipAuthoredRootShowsItsSummaryAndTheMainListStaysClean() async throws {
        let skip = try await open("skip")
        XCTAssertEqual(client.messages.map(\.id), ["skip-root", "skip-top"], "Thread replies stay out of the main list")
        XCTAssertEqual(client.historyMessages.count, 4)
        let root = try message("skip-root")
        XCTAssertEqual(root.sender, "skip")
        let summary = try XCTUnwrap(client.threadSummary(for: root))
        XCTAssertEqual(summary.replyCount, 2)
        XCTAssertEqual(summary.lastReplyAt, DMThreadDates.parse("2026-11-01T10:02:00.000Z"))
        XCTAssertNil(client.threadSummary(for: try message("skip-top")))
        XCTAssertFalse(client.threadIsUnread(root, in: skip), "Replies older than the first sight are read")
    }

    func testALayeredLeadRootOpensWithItsRepliesInOrder() async throws {
        let lead = try await open("layered-lead")
        XCTAssertEqual(client.messages.map(\.id), ["lead-root", "lead-top"])
        client.openThread(for: try message("lead-root"), in: lead)
        await client.loadThread()
        let thread = try XCTUnwrap(client.openThread)
        XCTAssertEqual(thread.root?.id, "lead-root")
        XCTAssertEqual(thread.root?.sender, "layered-lead")
        XCTAssertEqual(thread.replies.map(\.id), ["lead-r1"])
        XCTAssertTrue(thread.loaded)
        XCTAssertTrue(server.threadReads.contains("lead-root"))
    }

    func testANestedReplyKeepsTheRootAndNamesItsParent() async throws {
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        let parent = try XCTUnwrap(client.openThread?.replies.first { $0.id == "skip-r2" })
        client.setThreadReplyTarget(parent)

        let outcome = await client.sendThreadReply("Ship the delivery fix first")
        XCTAssertEqual(outcome, .sent(messageID: "sent-1"))
        let post = try XCTUnwrap(server.posts.last)
        XCTAssertEqual(post.path, "/messages/skip-r2/replies")
        XCTAssertEqual(post.body as NSDictionary,
                       ["text": "Ship the delivery fix first", "thread_id": "skip-root", "reply_to": "skip-r2"])
        let thread = try XCTUnwrap(client.openThread)
        XCTAssertEqual(thread.replies.map(\.id), ["skip-r1", "skip-r2", "sent-1"])
        XCTAssertEqual(thread.replies.last?.thread.threadID, "skip-root")
        XCTAssertEqual(thread.replies.last?.thread.replyToMessageID, "skip-r2")
        XCTAssertNil(thread.replyTargetID, "After a send the composer answers the root again")
        XCTAssertEqual(client.threadSummary(for: try message("skip-root"))?.replyCount, 3, "The root summary counts it")

        // A reply to the root names the root twice.
        _ = await client.sendThreadReply("And a note for everyone")
        XCTAssertEqual(server.posts.last?.body as NSDictionary?,
                       ["text": "And a note for everyone", "thread_id": "skip-root", "reply_to": "skip-root"])

        // The next history read keeps the replies out of the main list.
        await client.loadHistory(for: skip)
        XCTAssertEqual(client.messages.map(\.id), ["skip-root", "skip-top"])
        XCTAssertEqual(client.threadSummary(for: try message("skip-root"))?.replyCount, 4)
    }

    func testOpeningAReplyOpensItsRootWithTheReplyAsTarget() async throws {
        let skip = try await open("skip")
        let reply = try XCTUnwrap(client.historyMessages.first { $0.id == "skip-r1" })
        client.openThread(for: reply, in: skip)
        XCTAssertEqual(client.openThread?.rootID, "skip-root")
        XCTAssertEqual(client.openThread?.replyTargetID, "skip-r1")
    }

    func testARealtimeReplyUpdatesTheOpenThreadAndTheRootSummary() async throws {
        let lead = try await open("layered-lead")
        client.openThread(for: try message("lead-root"), in: lead)
        await client.loadThread()
        XCTAssertEqual(client.threadSummary(for: try message("lead-root"))?.replyCount, 1)

        // The agent answers in the thread; the push names the root and parent.
        server.history["dm_lead"]!.append(FakeRelay.row("lead-r2", from: "layered-lead", minute: 50,
                                                        thread: "lead-root", replyTo: "lead-r1"))
        let event = try XCTUnwrap(DMThreadEvent(["conversation_id": "dm_lead", "thread_id": "lead-root",
                                                 "message_id": "lead-r2", "reply_to_message_id": "lead-r1"]))
        await client.applyThreadEvent(event, in: lead)

        XCTAssertEqual(client.openThread?.replies.map(\.id), ["lead-r1", "lead-r2"])
        let summary = try XCTUnwrap(client.threadSummary(for: try message("lead-root")))
        XCTAssertEqual(summary.replyCount, 2)
        XCTAssertEqual(summary.lastReplyAt, DMThreadDates.parse("2026-11-01T10:50:00.000Z"))
        XCTAssertEqual(client.messages.map(\.id), ["lead-root", "lead-top"], "The reply stays out of the main list")
    }

    func testUnreadIsTrackedPerThread() async throws {
        let skip = try await open("skip")
        // Two new agent replies after this device first saw the DM, in two threads.
        let now = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date().addingTimeInterval(60))
        var top = FakeRelay.row("skip-root-2", from: "skip", minute: 40)
        top["created_at"] = now
        var inFirst = FakeRelay.row("skip-r3", from: "skip", minute: 41, thread: "skip-root", replyTo: "skip-r2")
        inFirst["created_at"] = now
        var inSecond = FakeRelay.row("skip-root-2-r1", from: "skip", minute: 42, thread: "skip-root-2", replyTo: "skip-root-2")
        inSecond["created_at"] = now
        server.history["dm_skip"]! += [top, inFirst, inSecond]
        await client.loadHistory(for: skip)
        let first = try message("skip-root"), second = try message("skip-root-2")
        XCTAssertTrue(client.threadIsUnread(first, in: skip))
        XCTAssertTrue(client.threadIsUnread(second, in: skip))

        client.openThread(for: first, in: skip)
        await client.loadThread()
        XCTAssertFalse(client.threadIsUnread(first, in: skip), "Reading a thread clears its own unread state")
        XCTAssertTrue(client.threadIsUnread(second, in: skip), "Another thread stays unread")

        // The state survives a new client (an app restart).
        client.closeThread()
        let restarted = RelayClient()
        restarted.paired = true
        restarted.cloudWorkspaceID = workspace
        restarted.isAppActive = { true }
        client = restarted
        let again = try await open("skip")
        let restartedRoot = try message("skip-root")
        XCTAssertFalse(client.threadIsUnread(restartedRoot, in: again),
                       "read=\(client.threadReadState.readAt) base=\(client.threadReadState.baselines) summary=\(String(describing: client.threadSummary(for: restartedRoot)))")
        XCTAssertTrue(client.threadIsUnread(try message("skip-root-2"), in: again))
    }

    func testAThreadIDEqualToTheConversationIDIsTopLevel() async throws {
        // An older writer used the conversation's identity as its thread ID.
        server.history["dm_skip"]!.append(FakeRelay.row("legacy", from: "skip", minute: 20, thread: "dm_skip"))
        let skip = try await open("skip")
        XCTAssertEqual(client.messages.map(\.id), ["skip-root", "skip-top", "legacy"], "It stays in the main list")
        XCTAssertNil(try message("legacy").thread.threadID)
        XCTAssertNil(client.threadIndex.summary(for: "dm_skip"), "A conversation ID never gets a thread summary")
        client.openThread(for: try message("legacy"), in: skip)
        XCTAssertEqual(client.openThread?.rootID, "legacy", "Its thread is rooted at the message, never the conversation")

        // Loaded from the server, the root is still top level, and a reply to it is sent.
        await client.loadThread()
        XCTAssertEqual(client.openThread?.root?.id, "legacy")
        XCTAssertNil(client.openThread?.root?.thread.threadID)
        let outcome = await client.sendThreadReply("Starting a thread here")
        XCTAssertEqual(outcome, .sent(messageID: "sent-1"))
        XCTAssertEqual(server.posts.last?.body as NSDictionary?,
                       ["text": "Starting a thread here", "thread_id": "legacy", "reply_to": "legacy"])
        XCTAssertEqual(client.openThread?.replies.map(\.id), ["sent-1"], "The sent reply shows in the thread")
        XCTAssertEqual(client.threadSummary(for: try message("legacy"))?.replyCount, 1)
    }

    func testAnAnswerNamingTheConversationAsItsThreadUsesTheRequestedRoot() async throws {
        server.answerThreadID = "dm_skip"
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        _ = await client.sendThreadReply("Answer with the conversation as thread")
        XCTAssertEqual(client.openThread?.replies.last?.id, "sent-1")
        XCTAssertEqual(client.openThread?.replies.last?.thread.threadID, "skip-root")
    }

    func testASentReplyWithNullThreadFieldsInTheAnswerStillShows() async throws {
        server.nullThreadFieldsInAnswer = true
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        let outcome = await client.sendThreadReply("Answer with nulls")
        XCTAssertEqual(outcome, .sent(messageID: "sent-1"))
        let sent = try XCTUnwrap(client.openThread?.replies.last)
        XCTAssertEqual(sent.id, "sent-1", "Shown at once, before any re-read")
        XCTAssertEqual(sent.thread.threadID, "skip-root")
        XCTAssertEqual(sent.thread.replyToMessageID, "skip-root")
        XCTAssertEqual(client.threadSummary(for: try message("skip-root"))?.replyCount, client.openThread?.replies.count)
    }

    func testManyNewerRepliesKeepTheRootAndItsChipInTheMainList() async throws {
        // 150 replies newer than the root: the root is not on the first page.
        for index in 0..<150 {
            server.history["dm_skip"]!.append(FakeRelay.row("skip-many-\(index)", from: index.isMultiple(of: 2) ? "skip" : me,
                                                            minute: 0, thread: "skip-root", replyTo: "skip-root"))
            server.history["dm_skip"]![server.history["dm_skip"]!.count - 1]["created_at"] = FakeRelay.stamp(index)
        }
        _ = try await open("skip")
        XCTAssertEqual(client.messages.map(\.id), ["skip-root", "skip-top"], "Both top-level messages show")
        XCTAssertEqual(client.threadSummary(for: try message("skip-root"))?.replyCount, 152)
        XCTAssertGreaterThan(server.historyQueries.count, 1, "Older pages were read")
        XCTAssertTrue(server.historyQueries.dropFirst().allSatisfy { $0.contains("before=") })
    }

    func testARootBeyondThePagesReadIsReadOnItsOwnOncePerOpening() async throws {
        // 1,050 newer replies: more than the pages read, all in one thread.
        for index in 0..<1_050 {
            var row = FakeRelay.row("skip-flood-\(index)", from: "skip", minute: 0, thread: "skip-root", replyTo: "skip-root")
            row["created_at"] = FakeRelay.stamp(index)
            server.history["dm_skip"]!.append(row)
        }
        let skip = try await open("skip")
        XCTAssertEqual(server.historyQueries.count, DMHistoryPaging.maxPages)
        XCTAssertEqual(client.messages.first?.id, "skip-root", "The root shows, oldest first")
        XCTAssertEqual(client.threadSummary(for: try message("skip-root"))?.replyCount, 1_052)
        XCTAssertEqual(server.threadReads, ["skip-root"], "Read through the thread endpoint")
        await client.loadHistory(for: skip)
        XCTAssertEqual(server.threadReads, ["skip-root"], "Kept for the opening, not read again")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        XCTAssertEqual(client.openThread?.replies.count, 1_052)
    }

    func testAFailedOlderPageKeepsTheRowsAlreadyRead() async throws {
        for index in 0..<150 {
            var row = FakeRelay.row("skip-many-\(index)", from: "skip", minute: 0, thread: "skip-root", replyTo: "skip-root")
            row["created_at"] = FakeRelay.stamp(index)
            server.history["dm_skip"]!.append(row)
        }
        server.olderPagesFail = true
        server.failingThreadReads = ["skip-root"]
        let skip = try await open("skip")
        XCTAssertTrue(server.historyQueries.last?.contains("before=") ?? false, "An older page was asked for and failed")
        XCTAssertTrue(client.historyLoaded(for: skip), "The first page still loads the conversation")
        XCTAssertEqual(client.historyMessages.count, 100)
        XCTAssertEqual(client.messages.map(\.id), [], "Every row read is a reply; none leaks into the main list")
        XCTAssertEqual(server.threadReads, ["skip-root"])

        // A root that could not be read is not asked for again this opening.
        await client.loadHistory(for: skip)
        XCTAssertEqual(server.threadReads, ["skip-root"])

        // Once the server recovers, a new opening reads it all.
        server.olderPagesFail = false
        server.failingThreadReads = []
        client.selectConversation(nil)
        let again = try await open("skip")
        XCTAssertEqual(client.messages.map(\.id), ["skip-root", "skip-top"])
        XCTAssertNotNil(client.threadSummary(for: try message("skip-root")))
        _ = again
    }

    func testAShortConversationReadsOnePage() async throws {
        _ = try await open("skip")
        XCTAssertEqual(server.historyQueries, ["limit=100"], "A history shorter than a page needs no older page")
    }

    func testALongThreadLoadsEveryReply() async throws {
        for index in 0..<1_050 {
            var row = FakeRelay.row("lead-long-\(index)", from: "layered-lead", minute: 0, thread: "lead-root", replyTo: "lead-root")
            row["created_at"] = FakeRelay.stamp(index)
            server.history["dm_lead"]!.append(row)
        }
        let lead = try await open("layered-lead")
        client.openThread(for: try message("lead-root"), in: lead)
        await client.loadThread()
        XCTAssertEqual(client.openThread?.replies.count, 1_051, "Past 1,000 replies every reply loads")
        XCTAssertEqual(client.openThread?.replies.last?.id, "lead-long-1049")
    }

    func testRepliesTheServerCountsButHasNotServedStayUnread() async throws {
        let skip = try await open("skip")
        // The server reports a newer reply than any it serves to this read.
        let newer = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date().addingTimeInterval(120))
        server.summaryOverride["skip-root"] = (3, newer)
        await client.loadHistory(for: skip)
        let root = try message("skip-root")
        XCTAssertTrue(client.threadIsUnread(root, in: skip))
        client.openThread(for: root, in: skip)
        await client.loadThread()
        XCTAssertEqual(client.openThread?.replies.count, 2)
        XCTAssertTrue(client.threadIsUnread(root, in: skip), "Only the replies that loaded are marked read")
    }

    func testAThreadReplyFromAnotherConversationIsIgnored() async throws {
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        let reads = server.threadReads.count
        let event = DMThreadEvent(conversationID: "dm_lead", messageID: "x", threadID: "lead-root", replyToMessageID: nil)
        await client.applyThreadEvent(event, in: skip)
        XCTAssertEqual(server.threadReads.count, reads, "Another DM's reply does not reload this thread")
        XCTAssertEqual(client.openThread?.rootID, "skip-root")
    }

    // MARK: Opening a thread from a push, and the server read cursor

    /// Lets the cursor POST, sent from a task, reach the fake server.
    private func settle() async {
        for _ in 0..<20 {
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    func testAThreadPushOpensTheThreadByItsRootBeforeHistoryLoads() async throws {
        await client.refresh()
        let lead = try XCTUnwrap(client.conversations.first { $0.name == "layered-lead" })
        client.selectConversation(lead)
        // As a tapped notification does: the thread opens before DM history is read.
        client.openThread(rootID: "lead-root", in: lead)
        XCTAssertEqual(client.openThread?.rootID, "lead-root")
        XCTAssertNil(client.openThread?.root, "The root comes from the thread read")
        await client.loadThread()
        let thread = try XCTUnwrap(client.openThread)
        XCTAssertEqual(thread.root?.id, "lead-root")
        XCTAssertEqual(thread.replies.map(\.id), ["lead-r1"])
        XCTAssertNil(thread.replyTargetID, "The composer answers the root")
        await client.loadHistory(for: lead)
        XCTAssertEqual(client.openThread?.rootID, "lead-root", "Loading the DM underneath keeps the thread open")
    }

    func testAConversationIDIsNeverOpenedAsAThread() async throws {
        await client.refresh()
        let lead = try XCTUnwrap(client.conversations.first { $0.name == "layered-lead" })
        client.selectConversation(lead)
        client.openThread(rootID: "dm_lead", in: lead)
        XCTAssertNil(client.openThread)
        client.openThread(rootID: "", in: lead)
        XCTAssertNil(client.openThread)
    }

    func testWithoutTheCursorOnTheServerNoReadIsSent() async throws {
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(client.threadServerRead, .unknown)
        XCTAssertEqual(server.cursorPosts, [])
        XCTAssertFalse(client.threadIsUnread(try message("skip-root"), in: skip), "Unread stays on the device")
    }

    func testTheCursorMovesToTheNewestLoadedReplyOnceTheServerShowsIt() async throws {
        server.cursorAdvertised = true
        server.sentPrefix = "skip-r9-"
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(client.threadServerRead, .supported)
        XCTAssertEqual(server.cursorPosts, ["dm_skip/skip-root>skip-r2"])

        // Reading again with nothing new sends nothing: the server already holds it.
        await client.loadThread()
        await client.loadHistory(for: skip)
        await settle()
        XCTAssertEqual(server.cursorPosts.count, 1)

        // A new reply moves it on, once.
        _ = await client.sendThreadReply("On it")
        await settle()
        XCTAssertEqual(server.cursorPosts, ["dm_skip/skip-root>skip-r2", "dm_skip/skip-root>skip-r9-1"])
        await client.loadThread()
        await settle()
        XCTAssertEqual(server.cursorPosts.count, 2)
    }

    func testACursorTheServerAlreadyHoldsIsNotResent() async throws {
        server.cursorAdvertised = true
        server.serverLastRead["skip-root"] = "skip-r2"
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(server.cursorPosts, [])
    }

    func testAServerWithoutTheRouteTurnsTheCursorOffForTheSession() async throws {
        server.cursorAdvertised = true
        server.cursorRefusal = RelayAPIError(message: "Not Found", status: 404)
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(client.threadServerRead, .unsupported)
        XCTAssertNil(client.error, "A failed cursor call shows nothing")
        server.cursorRefusal = nil
        _ = await client.sendThreadReply("Still here")
        await settle()
        XCTAssertEqual(server.cursorPosts.count, 1, "No further cursor calls this session")
        XCTAssertFalse(client.threadIsUnread(try message("skip-root"), in: skip), "Unread stays on the device")
    }

    func testAMissingThreadKeepsTheCursorOnButDoesNotResend() async throws {
        server.cursorAdvertised = true
        server.cursorRefusal = RelayAPIError(message: "Thread not found", status: 404, code: "thread_not_found")
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(client.threadServerRead, .supported)
        await client.loadThread()
        await settle()
        XCTAssertEqual(server.cursorPosts.count, 1, "The refused cursor is not sent again")
    }

    func testATransientFailureIsSentAgainOnTheNextRead() async throws {
        server.cursorAdvertised = true
        server.cursorRefusal = RelayAPIError(message: "Busy", status: 503)
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        server.cursorRefusal = nil
        await client.loadThread()
        await settle()
        XCTAssertEqual(server.cursorPosts, ["dm_skip/skip-root>skip-r2", "dm_skip/skip-root>skip-r2"])
        XCTAssertEqual(client.threadServerRead, .supported)
    }
    func testUnknownAndCrossConversationPushRootsAreDiscarded() async throws {
        let skip = try await open("skip")
        for root in ["unknown-root", "lead-root"] {
            client.openThread(rootID: root, in: skip)
            await client.loadThread()
            await settle()
            XCTAssertNil(client.openThread)
            XCTAssertFalse(server.threadReads.contains(root), "Unbound roots never reach the global replies API")
        }
        XCTAssertTrue(server.cursorPosts.isEmpty)
    }

    func testSignOutDiscardsAPendingTap() async {
        let state = RelayPushState.shared
        state.open(.thread(DMThreadEvent(conversationID: "dm_skip", messageID: nil,
                                       threadID: "skip-root", replyToMessageID: nil)))
        await client.signOut()
        XCTAssertNil(state.pendingConversationID)
        XCTAssertNil(state.pendingThread)
    }

    func testWorkspaceSwitchDiscardsAPendingTap() {
        let state = RelayPushState.shared
        state.open(.thread(DMThreadEvent(conversationID: "dm_skip", messageID: nil,
                                       threadID: "skip-root", replyToMessageID: nil)))
        client.cloudWorkspaceID = "another-workspace"
        XCTAssertNil(state.pendingConversationID)
        XCTAssertNil(state.pendingThread)
    }

    func testInactiveToActiveMarksLoadedThreadRead() async throws {
        server.cursorAdvertised = true
        var active = false
        client.isAppActive = { active }
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertTrue(server.cursorPosts.isEmpty)
        active = true
        client.sceneChanged(foreground: true)
        await settle()
        XCTAssertEqual(server.cursorPosts, ["dm_skip/skip-root>skip-r2"])
        client.sceneChanged(foreground: true)
        await settle()
        XCTAssertEqual(server.cursorPosts.count, 1)
    }

    func testRepliesWithoutDatesStillAdvanceServerCursor() async throws {
        server.cursorAdvertised = true
        server.history["dm_skip"] = server.history["dm_skip"]!.map { row in
            var row = row
            if row["thread_id"] as? String == "skip-root" { row["created_at"] = nil }
            return row
        }
        let skip = try await open("skip")
        client.openThread(for: try message("skip-root"), in: skip)
        await client.loadThread()
        await settle()
        XCTAssertEqual(server.cursorPosts, ["dm_skip/skip-root>skip-r2"])
    }

}
