import XCTest
@testable import AgentRelayiPad

final class MessageThreadsTests: XCTestCase {
    private func message(_ id: String, root: String? = nil, count: Int = 0) -> RelayMessage {
        var raw: JSONObject = ["id": id, "text": id, "agent_name": "peer", "reply_count": count]
        if let root { raw["thread_id"] = root }
        return RelayMessage(raw, index: 0)
    }

    func testDecodesThreadAliasesAndOptionalMetadata() {
        for key in ["thread_id", "threadId", "parent_id", "parentId", "reply_to", "replyTo"] {
            let reply = RelayMessage(["id": "reply", key: "root"], index: 0)
            XCTAssertEqual(reply.thread.rootID, "root", key)
        }
        for key in ["thread_reply_count", "threadReplyCount", "reply_count", "replyCount"] {
            XCTAssertEqual(RelayMessage([key: "12"], index: 0).thread.replyCount, 12)
        }
        let metadata = MessageThreadMetadata(["thread_id": NSNull(), "parent_id": "root", "reply_count": -4,
            "thread_participants": ["alice", ["agent_name": "bob"], NSNull()], "last_reply_at": "2026-12-25T12:00:00Z"])
        XCTAssertEqual(metadata.rootID, "root")
        XCTAssertEqual(metadata.replyCount, 0)
        XCTAssertEqual(metadata.participants, ["alice", "bob"])
        XCTAssertNotNil(metadata.lastReplyAt)
        XCTAssertNil(MessageThreadMetadata(["thread_id": "self"], messageID: "self").rootID)
        XCTAssertEqual(MessageThreadMetadata(["reply_count": NSNull(), "thread_participants": 5]).replyCount, 0)
    }

    func testTimelineGroupsRepliesWithoutDroppingOrphansOrDoubleCounting() {
        let rows = [message("root", count: 4), message("reply", root: "root"), message("reply", root: "root"),
                    message("orphan", root: "older-root"), message("other")]
        XCTAssertEqual(MessageThreads.timeline(rows).map(\.id), ["root", "orphan", "other"])
        XCTAssertEqual(MessageThreads.replyCount(for: rows[0], in: rows), 4)
        XCTAssertEqual(MessageThreads.replyCount(for: message("root"), in: rows), 1)
        let timeline = SessionTimeline.items(messages: rows, events: [])
        XCTAssertEqual(timeline.map(\.id), ["root", "orphan", "other"])
    }

    func testThreadMetadataSurvivesLegacyDMRefreshAndPreventsDuplicates() {
        let thread = RelayMessageThread(parent: message("root", count: 1), replies: [message("reply", root: "root")])
        let refreshed = MessageThreads.applying(["root": thread], to: [message("root"), message("reply")])
        XCTAssertEqual(refreshed[0].thread.replyCount, 1)
        XCTAssertEqual(refreshed[1].thread.rootID, "root")
        XCTAssertEqual(MessageThreads.timeline(refreshed).map(\.id), ["root"])
    }

    func testSessionLogGroupsThreadsAcrossDMAndSharedHistory() {
        var reply = AgentRelayLog.Message(id: "reply", sender: "peer", counterpart: "me", incoming: false,
                                         text: "follow up", date: nil)
        reply.thread = MessageThreadMetadata(["threadId": "root"])
        let root = AgentRelayLog.Message(id: "root", sender: "peer", counterpart: "me", incoming: false,
                                        text: "question", date: nil)
        XCTAssertEqual(SessionTimeline.items(messages: [], events: [], relayLog: [root, reply]).count, 1)
        XCTAssertEqual(SessionTimeline.items(messages: [message("root")], events: [], relayLog: [reply]).map(\.id), ["root"])
        XCTAssertEqual(SessionTimeline.items(messages: [], events: [], relayLog: [reply]).count, 1)
    }

    func testReplyRequestKeepsBodyAndIdempotencyKeyAcrossCredentialRefresh() throws {
        let request = RelayRequestSpec(url: URL(string: "https://relay.example/v1/messages/root/replies")!,
                                       token: "first", method: "POST", body: ["text": "Thread answer"],
                                       idempotencyKey: "same-retry-key")
        let original = try request.urlRequest()
        let resent = try request.resent(with: "refreshed").urlRequest()
        XCTAssertEqual(original.httpBody, resent.httpBody)
        XCTAssertEqual(resent.value(forHTTPHeaderField: "Idempotency-Key"), "same-retry-key")
        XCTAssertEqual(resent.value(forHTTPHeaderField: "Authorization"), "Bearer refreshed")
        XCTAssertEqual(resent.url?.path, "/v1/messages/root/replies")
    }

    func testPendingRepliesMatchOnlyTheirOwnThreadAndKeepRetryIdentity() {
        let now = Date()
        var pending = OutgoingMessages()
        let send = pending.begin(agentID: "peer", text: "yes", attachments: [], history: [], now: now,
                                 id: "retry-key", threadID: "root")
        pending.finish(send.id, attempt: 1, outcome: .failed)
        let unrelated = OutgoingHistoryRow(id: "main", text: "yes", attachmentIDs: [], mine: true, createdAt: now)
        guard case .post(let retry) = pending.retry(send.id, history: [unrelated]) else { return XCTFail("must not match main timeline") }
        XCTAssertEqual(retry.id, "retry-key")
        XCTAssertEqual(retry.threadID, "root")
        XCTAssertEqual(retry.attempt, 2)
        var applied = unrelated
        applied.threadID = "root"
        pending.reconcile(agentID: "peer", with: [applied])
        XCTAssertTrue(pending.all.isEmpty)
    }
}

@MainActor
final class MessageThreadReaderTests: XCTestCase {
    private func raw(_ id: String, root: String? = nil) -> JSONObject {
        var raw: JSONObject = ["id": id, "text": id, "agent_name": "peer", "created_at": "2026-12-25T12:00:00Z"]
        if let root { raw["thread_id"] = root }
        return raw
    }

    func testReadsAllPagesInOrderAndDeduplicatesOverlappingReplies() async throws {
        var paths: [String] = []
        let first = (1...100).map { raw(String($0), root: "root") }
        let thread = try await MessageThreadReader.read(messageID: "root") { path in
            paths.append(path)
            return ["parent": self.raw("root"), "replies": paths.count == 1 ? first : [self.raw("100", root: "root"), self.raw("101", root: "root")]]
        }
        XCTAssertEqual(paths, ["/messages/root/replies?limit=100", "/messages/root/replies?limit=100&after=100"])
        XCTAssertEqual(thread.replies.map(\.id), (1...101).map(String.init))
        XCTAssertEqual(thread.parent.thread.replyCount, 101)
    }

    func testOpeningAnOrphanReplyResolvesCanonicalRoot() async throws {
        var paths: [String] = []
        let thread = try await MessageThreadReader.read(messageID: "reply") { path in
            paths.append(path)
            return paths.count == 1 ? ["parent": self.raw("reply", root: "root"), "replies": []]
                : ["parent": self.raw("root"), "replies": [self.raw("reply", root: "root")]]
        }
        XCTAssertEqual(thread.parent.id, "root")
        XCTAssertEqual(thread.replies.map(\.id), ["reply"])
        XCTAssertEqual(paths.count, 2)
    }

    func testRefusesMalformedResponseInsteadOfShowingAnEmptyThread() async {
        do {
            _ = try await MessageThreadReader.read(messageID: "root") { _ in ["replies": []] }
            XCTFail("must fail")
        } catch { XCTAssertTrue(error is RelayAPIError) }
    }

    func testRefusesRepeatedPaginationCursor() async {
        var calls = 0
        do {
            _ = try await MessageThreadReader.read(messageID: "root") { _ in
                calls += 1
                return ["parent": self.raw("root"), "replies": (1...100).map { self.raw(String($0), root: "root") }]
            }
            XCTFail("must fail")
        } catch { XCTAssertEqual(calls, 2) }
    }

    func testEmptyThreadCanStartWithFirstReplyAndPathsEncodeIDs() async throws {
        let thread = try await MessageThreadReader.read(messageID: "root") { _ in ["parent": self.raw("root"), "replies": []] }
        XCTAssertEqual(thread.replies.count, 0)
        XCTAssertEqual(thread.parent.id, "root")
        XCTAssertEqual(MessageThreadReader.path("root/one"), "/messages/root%2Fone/replies")
        XCTAssertNil(MessageThreadReader.path(""))
    }
}

@MainActor
final class MessageThreadClientTests: XCTestCase {
    override func tearDown() {
        RelayUITestFixture.unitTestResponder = nil
        super.tearDown()
    }

    private func raw(_ id: String, root: String? = nil) -> JSONObject {
        var data: JSONObject = ["id": id, "text": "Message", "agent_name": "peer"]
        if let root { data["thread_id"] = root }
        return data
    }

    func testReadUpdatesParentCountAndGroupingWithoutChangingSelection() async throws {
        let client = RelayClient()
        client.paired = true
        let peer = RelayAgent(relay: ["name": "peer"])
        client.selectConversation(peer)
        client.messages = [RelayMessage(raw("root"), index: 0), RelayMessage(raw("reply"), index: 1)]
        RelayUITestFixture.unitTestResponder = { path, method, _ in
            XCTAssertEqual(path, "/messages/root/replies?limit=100")
            XCTAssertEqual(method, "GET")
            return ["parent": self.raw("root"), "replies": [self.raw("reply", root: "root")]]
        }
        _ = try await client.loadMessageThread("root")
        XCTAssertEqual(client.selectedConversation, peer.id)
        XCTAssertEqual(client.messages[0].thread.replyCount, 1)
        XCTAssertEqual(MessageThreads.timeline(client.messages).map(\.id), ["root"])
        client.advanceSessionGeneration()
        XCTAssertTrue(client.messageThreads.isEmpty)
    }

    func testThreadReplyUsesSameEndpointForChannelsAndDMs() async throws {
        for peer in [RelayAgent(relay: ["name": "peer"]), RelayAgent(channel: ["name": "launch"], joined: true)] {
            let client = RelayClient()
            client.paired = true
            var posts: [(String, JSONObject)] = []
            RelayUITestFixture.unitTestResponder = { path, method, body in
                if method == "POST" {
                    posts.append((path, body ?? [:]))
                    return self.raw("reply", root: "root")
                }
                return ["parent": self.raw("root"), "replies": [self.raw("reply", root: "root")]]
            }
            let outcome = await client.send("Thread answer", attachments: [], to: peer,
                                            idempotencyKey: "same-retry-key", alerts: false, threadID: "root")
            XCTAssertEqual(outcome, .accepted(messageID: "reply"))
            XCTAssertEqual(posts.count, 1)
            XCTAssertEqual(posts.first?.0, "/messages/root/replies")
            XCTAssertEqual(posts.first?.1["text"] as? String, "Thread answer")
            XCTAssertNil(posts.first?.1["to"])
            await Task.yield()
            client.paired = false
        }
    }

    func testThreadReplyRefusesAttachmentsBeforePosting() async {
        let client = RelayClient()
        client.paired = true
        var posts = 0
        RelayUITestFixture.unitTestResponder = { _, method, _ in
            if method == "POST" { posts += 1 }
            return JSONObject()
        }
        let file = RelayAttachment(fileID: "file", filename: "file.txt", contentType: "text/plain", sizeBytes: 10)
        let outcome = await client.send("answer", attachments: [file], to: RelayAgent(relay: ["name": "peer"]),
                                        alerts: false, threadID: "root")
        XCTAssertEqual(outcome, .failed)
        XCTAssertEqual(posts, 0)
        client.paired = false
    }
}
