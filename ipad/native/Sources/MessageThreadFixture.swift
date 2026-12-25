#if DEBUG
import Foundation

/// Offline thread rendering, sending and foreground reconciliation coverage.
enum MessageThreadFixture {
    private static var enabled: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestMessageThreads") }
    private static var reads = 0
    private static var replies: [JSONObject] = [message("m_thread_reply", sender: "builder", text: "Existing thread reply", root: "m_thread_root")]
    private static var parent: JSONObject { message("m_thread_root", sender: "builder", text: "Thread root") }

    private static func message(_ id: String, sender: String, text: String, root: String? = nil) -> JSONObject {
        var row: JSONObject = ["id": id, "agent_name": sender, "agent_id": "a_\(sender)", "text": text,
                               "created_at": "2026-12-25T12:00:00Z"]
        if let root { row["thread_id"] = root }
        return row
    }

    static func response(_ path: String, method: String, body: JSONObject?) -> Any? {
        guard enabled else { return nil }
        if path.hasPrefix("/dm/dm_builder/messages") {
            var root = parent
            root["reply_count"] = replies.count
            return Array(replies.reversed()) + [root]
        }
        if path.hasPrefix("/messages/m_thread_root/replies") {
            if method == "POST" {
                var reply = message("m_thread_sent", sender: "ui-test-person", text: body?["text"] as? String ?? "", root: "m_thread_root")
                reply["created_at"] = "2026-12-25T12:00:05Z"
                if !replies.contains(where: { $0["id"] as? String == "m_thread_sent" }) { replies.append(reply) }
                return reply
            }
            reads += 1
            if reads == 2, ProcessInfo.processInfo.arguments.contains("-RelayUITestThreadLiveReply") {
                var reply = message("m_thread_live", sender: "builder", text: "Live thread reply", root: "m_thread_root")
                reply["created_at"] = "2026-12-25T12:00:03Z"
                replies.append(reply)
            }
            var root = parent
            root["reply_count"] = replies.count
            return ["parent": root, "replies": replies] as JSONObject
        }
        return nil
    }
}
#endif
