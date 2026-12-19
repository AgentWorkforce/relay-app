import XCTest
@testable import AgentRelayiPad

@MainActor
final class AlphaDMThreadLogTests: XCTestCase {
    func testOlderDMRootsKeepThreadMetadataWhileOtherConversationsStayReadOnly() async throws {
        let saved = UserDefaults.standard.string(forKey: "relay.mobileName")
        UserDefaults.standard.set("person", forKey: "relay.mobileName")
        defer {
            if let saved { UserDefaults.standard.set(saved, forKey: "relay.mobileName") }
            else { UserDefaults.standard.removeObject(forKey: "relay.mobileName") }
        }
        let agent = RelayAgent(relay: ["name": "skip", "id": "a-skip", "status": "active"])
        let root: JSONObject = ["id": "root", "agent_name": "skip", "text": "Older root", "reply_count": 1,
            "created_at": "2026-12-01T10:00:00Z", "last_reply_at": "2026-12-01T10:01:00Z",
            "attachments": [["file_id": "file", "filename": "note.txt", "content_type": "text/plain", "size_bytes": 4]]]
        let reply: JSONObject = ["id": "reply", "agent_name": "person", "text": "Only inside the thread",
            "thread_id": "root", "reply_to_message_id": "root", "created_at": "2026-12-01T10:01:00Z"]
        let other: JSONObject = ["id": "other", "agent_name": "skip", "text": "Another conversation"]
        let log = try await AgentRelayLogReader.read(agent: agent, previous: .init(), older: false) { path in
            if path == "/dm/conversations/all" {
                return [["id": "own-dm", "participants": ["person", "skip"]],
                        ["id": "other-dm", "participants": ["scout", "skip"]]] as [JSONObject]
            }
            if path.contains("/own-dm/") { return [reply, root] }
            if path.contains("/other-dm/") { return [other] }
            return [JSONObject]()
        }
        let direct = log.directMessages(conversationID: "own-dm", person: "person")
        XCTAssertEqual(direct.map(\.id), ["root", "reply"])
        XCTAssertEqual(direct.first?.thread.replyCount, 1)
        XCTAssertEqual(direct.first?.attachments.first?.id, "file")
        XCTAssertTrue(direct.last?.mine == true)
        XCTAssertTrue(log.directMessages(conversationID: "other-dm", person: "person").isEmpty)
        XCTAssertTrue(log.directMessages(conversationID: "own-dm", person: "different-person").isEmpty)

        let copy = SessionEvent(key: .init(source: "codex", machineID: "machine", kind: "prompt", eventID: "copy"),
            ts: SessionEventPage.date("2026-12-01T10:01:00Z"), kind: "prompt", actorRole: "user", content:
            "[via Agent Relay — from @person to @skip · message reply · ref abcdef123456]\n[reply: x]\n\nOnly inside the thread\n[end of Agent Relay message · ref abcdef123456]")
        let items = SessionTimeline.items(messages: [], events: [copy], me: "person",
                                           relayLog: Array(log.messages.values), conversationID: "own-dm")
        let messages = items.compactMap { if case .message(let message) = $0 { message } else { nil } }
        XCTAssertEqual(messages.map(\.id), ["root"], "The older root uses the thread-aware DM renderer; replies stay out")
        XCTAssertEqual(items.count, 2, "The other conversation remains a read-only event; transcript reply copies stay hidden")
        let deduplicated = SessionTimeline.items(messages: [try XCTUnwrap(direct.first)], events: [], me: "person",
                                                relayLog: Array(log.messages.values), conversationID: "own-dm")
        XCTAssertEqual(deduplicated.count, 2, "A root present in both DM history and Relay log appears once")
    }
    func testRelayLogSendDoesNotDuplicateItsPendingComposerBubble() {
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        let message = RelayMessage(["id": "sent", "agent_name": "person", "text": "Keep the pending bubble",
                                    "created_at": DMThreadDates.format(date)], index: 0)
        let row = AgentRelayLog.Message(id: message.id, sender: "person", counterpart: "person", incoming: true,
            text: message.text, date: date, conversationID: "own-dm", directMessage: message)
        let items = SessionTimeline.items(messages: [], events: [],
            pending: [.init(text: message.text, createdAt: date)], me: "person", relayLog: [row], conversationID: "own-dm")
        XCTAssertTrue(items.isEmpty, "The separately drawn pending bubble must not appear twice")
    }

    func testLiveReplyTranscriptCopyStaysHiddenBeforeTheRelayLogRefreshes() {
        let reply = RelayMessage(["id": "reply", "agent_name": "skip", "text": "A live thread reply",
                                  "thread_id": "root", "created_at": "2026-12-01T10:01:00Z"], index: 0)
        let copy = SessionEvent(key: .init(source: "codex", machineID: "machine", kind: "tool_use", eventID: "send"),
            ts: SessionEventPage.date("2026-12-01T10:01:00Z"), kind: "tool_use", content:
            "send_relay_message {\"to\": \"person\", \"text\": \"A live thread reply\"}", toolName: "send_relay_message")
        let items = SessionTimeline.items(messages: [], events: [copy], me: "person", threadReplies: [reply])
        XCTAssertTrue(items.isEmpty, "Even before a Relay-log read, known DM replies stay inside their thread")
    }

}
