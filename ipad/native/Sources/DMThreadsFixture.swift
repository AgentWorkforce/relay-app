#if DEBUG
import Foundation
import SwiftUI

/// Offline DM threads for UI tests, enabled with
/// `-RelayUITestConversations -RelayUITestThreads`. Two persistent agents,
/// `skip` and `layered-lead`, each have a DM whose history mixes roots,
/// thread replies and a top-level message, shaped like the agreed Relaycast
/// payloads (relay #2463). Thread reply POSTs are recorded and appear in the
/// thread. `-RelayUITestThreadRealtime` delivers a new nested reply from
/// `layered-lead` eight seconds after its DM history is first read;
/// `-RelayUITestThreadRealtimeInThread` delivers it eight seconds after its
/// thread is first read. The delivery goes through the app's push handler.
/// `-RelayUITestThreadPushTap` taps a `layered-lead` thread reply
/// notification (with `thread_id`) two seconds after the DM list is first
/// read; `-RelayUITestDMPushTap` taps the same notification without
/// `thread_id`. Both go through the app's notification tap handler.
/// `-RelayUITestThreadReadCursor` makes thread reads show the server's read
/// cursor, and records its POSTs with the reply POSTs as `read>root>message`.
/// All text is invented; nothing leaves the simulator.
enum DMThreadsFixture {
    static let me = "ui-test-person"
    static let skipConversation = "dm_skip"
    static let leadConversation = "dm_lead"
    static let skipRoot = "s_root_1"
    static let leadRoot = "l_root_1"
    static let realtimeReplyText = "Follow-up: the flaky check passed on retry."

    private final class State: @unchecked Sendable {
        let lock = NSLock()
        /// Every message of each DM, oldest first.
        var history: [String: [JSONObject]] = [:]
        var posts: [String] = []
        var sent = 0
        var realtimeScheduled = false
        var tapScheduled = false
    }
    private static let state: State = {
        let state = State()
        state.history = seed()
        return state
    }()

    static var enabled: Bool {
        RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestThreads")
    }
    private static var realtimeOnHistory: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestThreadRealtime") }
    private static var realtimeInThread: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestThreadRealtimeInThread") }
    private static var threadPushTap: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestThreadPushTap") }
    private static var dmPushTap: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestDMPushTap") }
    private static var readCursor: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestThreadReadCursor") }

    private static func message(_ id: String, from sender: String, text: String, at time: String,
                                thread: String? = nil, replyTo: String? = nil) -> JSONObject {
        var row: JSONObject = ["id": id, "agent_name": sender, "agent_id": "a_\(sender)", "text": text,
                               "created_at": time, "thread_id": thread ?? NSNull()]
        row["reply_to_message_id"] = replyTo ?? NSNull()
        return row
    }

    private static func seed() -> [String: [JSONObject]] {
        [
            skipConversation: [
                message(skipRoot, from: "skip", text: "Nightly triage is done: three pull requests need a review.",
                        at: "2026-10-08T12:00:00.000Z"),
                message("s_reply_1", from: me, text: "Which one is most urgent?", at: "2026-10-08T12:05:00.000Z",
                        thread: skipRoot, replyTo: skipRoot),
                message("s_reply_2", from: "skip", text: "The delivery fix: it blocks the other two.",
                        at: "2026-10-08T12:10:00.000Z", thread: skipRoot, replyTo: "s_reply_1"),
                message("s_top_2", from: me, text: "Thanks, I will look after lunch.", at: "2026-10-08T12:20:00.000Z"),
            ],
            leadConversation: [
                message(leadRoot, from: "layered-lead", text: "Staging smoke run finished.", at: "2026-10-08T12:30:00.000Z"),
                message("l_reply_1", from: "layered-lead", text: "All 14 checks are green.", at: "2026-10-08T12:35:00.000Z",
                        thread: leadRoot, replyTo: leadRoot),
                message("l_top_2", from: me, text: "Great, thank you.", at: "2026-10-08T12:40:00.000Z"),
            ],
        ]
    }

    /// Roots carry their reply count and newest reply time, as the server derives them.
    private static func withSummaries(_ rows: [JSONObject]) -> [JSONObject] {
        rows.map { row in
            guard row["thread_id"] is NSNull, let id = row["id"] as? String else { return row }
            let replies = rows.filter { $0["thread_id"] as? String == id }
            var root = row
            root["reply_count"] = replies.count
            root["last_reply_at"] = replies.compactMap { $0["created_at"] as? String }.max() ?? NSNull()
            return root
        }
    }

    private static func thread(_ id: String, peer: String, last: JSONObject?) -> JSONObject {
        ["id": id,
         "participants": [["agent_name": me, "agent_id": "a_me"], ["agent_name": peer, "agent_id": "a_\(peer)"]],
         "last_message": last ?? JSONObject()]
    }

    private static func agent(_ name: String, cli: String) -> JSONObject {
        ["name": name, "status": "active", "address": "\(name)@test-mini-321",
         "last_seen": Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date()),
         "metadata": ["host": "test-mini", "source": "relay-desktop", "cli": cli]]
    }

    /// The thread reply POSTs received, as `parent>thread_id>reply_to`.
    static var posts: [String] {
        state.lock.lock()
        defer { state.lock.unlock() }
        return state.posts
    }

    static func response(_ path: String, method: String, body: JSONObject?) -> Any? {
        guard enabled else { return nil }
        state.lock.lock()
        defer { state.lock.unlock() }
        let stamp = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
        if path == "/agents" || path.hasPrefix("/agents?") {
            return [["name": me, "type": "human", "persona": "My Own Profile", "status": "active"] as JSONObject,
                    agent("skip", cli: "claudecode"), agent("layered-lead", cli: "codex")]
        }
        if path == "/agents/skip" { return agent("skip", cli: "claudecode") }
        if path == "/agents/layered-lead" { return agent("layered-lead", cli: "codex") }
        if path == "/dm/conversations/all" {
            return [["id": leadConversation, "participants": [me, "layered-lead"]],
                    ["id": skipConversation, "participants": [me, "skip"]]] as [JSONObject]
        }
        for conversation in [skipConversation, leadConversation]
            where path.hasPrefix("/dm/conversations/\(conversation)/messages") {
            return Array(withSummaries(state.history[conversation] ?? []).reversed())
        }
        if path == "/inbox" { return RelayUITestReadPosts.inbox([]) }
        if path == "/dm/conversations" {
            if threadPushTap || dmPushTap { scheduleTap() }
            return [thread(leadConversation, peer: "layered-lead", last: state.history[leadConversation]?.last),
                    thread(skipConversation, peer: "skip", last: state.history[skipConversation]?.last)]
        }
        for conversation in [skipConversation, leadConversation] where path.hasPrefix("/dm/\(conversation)/messages") {
            if conversation == leadConversation, realtimeOnHistory { scheduleRealtime() }
            // Newest first, as Relaycast returns DM history.
            return Array(withSummaries(state.history[conversation] ?? []).reversed())
        }
        if method == "GET", path.hasPrefix("/messages/"), path.contains("/replies") {
            let root = String(path.dropFirst("/messages/".count).prefix { $0 != "/" })
            guard let (conversation, rows) = state.history.first(where: { $0.value.contains { $0["id"] as? String == root } }),
                  var parent = withSummaries(rows).first(where: { $0["id"] as? String == root }) else { return nil }
            if conversation == leadConversation, root == leadRoot, realtimeInThread { scheduleRealtime() }
            if readCursor {
                parent["unread_reply_count"] = 0
                parent["last_read_reply_id"] = NSNull()
            }
            return ["parent": parent, "replies": rows.filter { $0["thread_id"] as? String == root }] as JSONObject
        }
        if method == "POST", path.hasPrefix("/messages/"), path.hasSuffix("/replies") {
            let parentID = String(path.dropFirst("/messages/".count).dropLast("/replies".count))
            guard let (conversation, rows) = state.history.first(where: { $0.value.contains { $0["id"] as? String == parentID } }),
                  let parent = rows.first(where: { $0["id"] as? String == parentID }),
                  let text = body?["text"] as? String else { return nil }
            // Relaycast resolves the root from the parent.
            let root = (parent["thread_id"] as? String) ?? parentID
            state.posts.append("\(parentID)>\(body?["thread_id"] as? String ?? "-")>\(body?["reply_to"] as? String ?? "-")")
            state.sent += 1
            let reply = message("t_sent_\(state.sent)", from: me, text: text, at: stamp.format(Date()),
                                thread: root, replyTo: parentID)
            state.history[conversation, default: []].append(reply)
            var answer = reply
            answer["conversation_id"] = conversation
            DispatchQueue.main.async { DMThreadsFixturePosts.shared.update(posts) }
            return answer
        }
        if method == "POST", readCursor, path.hasPrefix("/dm/"), path.hasSuffix("/read"),
           let root = path.split(separator: "/").dropLast().last {
            state.posts.append("read>\(root)>\(body?["message_id"] as? String ?? "-")")
            DispatchQueue.main.async { DMThreadsFixturePosts.shared.update(posts) }
            return JSONObject()
        }
        if method == "POST", let id = RelayUITestReadPosts.messageID(readPath: path) {
            RelayUITestReadPosts.shared.record(id)
            return JSONObject()
        }
        return nil
    }

    /// Called with the lock held.
    private static func scheduleTap() {
        guard !state.tapScheduled else { return }
        state.tapScheduled = true
        var info: [AnyHashable: Any] = ["conversation_id": leadConversation, "message_id": "l_reply_1"]
        if threadPushTap {
            info["thread_id"] = leadRoot
            info["reply_to_message_id"] = leadRoot
        }
        guard let target = RelayNotificationTarget(info) else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
            MainActor.assumeIsolated { RelayPushState.shared.open(target) }
        }
    }

    /// Called with the lock held.
    private static func scheduleRealtime() {
        guard !state.realtimeScheduled else { return }
        state.realtimeScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) {
            state.lock.lock()
            let reply = message("l_reply_2", from: "layered-lead", text: realtimeReplyText,
                                at: Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date()),
                                thread: leadRoot, replyTo: "l_reply_1")
            state.history[leadConversation, default: []].append(reply)
            state.lock.unlock()
            // As an APNs payload would carry it.
            let info: [AnyHashable: Any] = ["conversation_id": leadConversation, "message_id": "l_reply_2",
                                            "thread_id": leadRoot, "reply_to_message_id": "l_reply_1"]
            if let event = DMThreadEvent(info) {
                NotificationCenter.default.post(name: RelayPushState.threadReplyArrived, object: event)
            }
        }
    }
}

/// The recorded thread reply POSTs, for the UI test probe.
final class DMThreadsFixturePosts: ObservableObject {
    static let shared = DMThreadsFixturePosts()
    @Published private(set) var posts: [String] = []
    func update(_ posts: [String]) { self.posts = posts }
}

/// An invisible element listing the recorded thread reply POSTs.
struct DMThreadsFixtureProbe: View {
    @ObservedObject private var posts = DMThreadsFixturePosts.shared
    var body: some View {
        Color.clear
            .frame(width: 1, height: 1)
            .allowsHitTesting(false)
            .accessibilityElement()
            .accessibilityLabel(posts.posts.isEmpty ? "none" : posts.posts.joined(separator: ","))
            .accessibilityIdentifier("ui-test-thread-posts")
    }
}
#endif
