#if DEBUG
import Foundation

/// `-RelayUITestSkip`: the cloud Skip lead in the fixture roster, answering
/// Home's questions over a synthetic DM thread a moment after each is sent, so
/// the "Checking…" line can be seen. Replies are invented text. With
/// `-RelayUITestOwnerApprovals` the waiting reply names the fixture's planner,
/// whose requests the thread then links. `-RelayUITestSkipSilent` never replies.
enum AlphaSkipFixture {
    static var enabled: Bool {
        RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestSkip")
    }
    private static var silent: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestSkipSilent") }
    static let thread = "dm_skip"
    static var waitSeconds: Int? {
        UserDefaults.standard.string(forKey: "RelayUITestSkipWaitSeconds").flatMap(Int.init)
    }
    /// How long Skip takes to answer.
    static let delay: TimeInterval = 5
    private static let lock = NSLock()
    nonisolated(unsafe) private static var _asked: [(text: String, at: Date)] = []
    private static var asked: [(text: String, at: Date)] { lock.withLock { _asked } }

    static var lead: JSONObject {
        ["id": "fixture-skip", "name": "skip", "status": "active", "address": "skip@cloud",
         "persona": "Workspace orchestrator", "metadata": ["source": "cloud"] as JSONObject]
    }
    static var report: String {
        "skipAsked=\(asked.count)" + (asked.last.map { " last=\($0.text)" } ?? "")
    }

    static func response(_ path: String, method: String, body: JSONObject?, me: String) -> Any? {
        guard enabled else { return nil }
        if method == "POST", path == "/dm", (body?["to"] as? String) == "skip" {
            lock.withLock { _asked.append((body?["text"] as? String ?? "", Date())) }
            return ["id": "m_me_skip_\(asked.count)", "conversation_id": thread] as JSONObject
        }
        if path.hasPrefix("/dm/\(thread)/messages") { return history(me: me) }
        return nil
    }

    /// The thread as the relay lists it, once something was asked.
    static func threadRow(me: String) -> JSONObject? {
        guard enabled, !asked.isEmpty else { return nil }
        return ["id": thread,
                "participants": [["agent_name": me, "agent_id": "a_me"], ["agent_name": "skip", "agent_id": "a_skip"]],
                "last_message": ["id": "m_me_skip_\(asked.count)", "agent_id": "a_me", "agent_name": me, "text": asked.last?.text ?? ""]]
    }

    /// Newest first, as Relaycast returns them.
    private static func history(me: String) -> [JSONObject] {
        var rows: [JSONObject] = []
        for (index, question) in asked.enumerated() {
            let stamp = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(question.at)
            rows.append(["id": "m_me_skip_\(index + 1)", "agent_name": me, "agent_id": "a_me", "text": question.text, "created_at": stamp])
            guard !silent, Date().timeIntervalSince(question.at) >= delay else { continue }
            rows.append(["id": "m_skip_\(index + 1)", "agent_name": "skip", "agent_id": "a_skip",
                         "text": answer(question.text), "created_at": stamp])
        }
        return rows.reversed()
    }

    private static func answer(_ question: String) -> String {
        if AlphaSkip.asksWhatsWaiting(question) {
            return OwnerApprovalFixture.enabled
                ? "One agent is waiting for you, and it's urgent. planner wants to merge demo/repo#12 and asks which day to use."
                : "Nothing is waiting for you right now. Every agent can keep going on its own."
        }
        if question.range(of: "today|done|get", options: [.regularExpression, .caseInsensitive]) != nil {
            return "builder's build passed, and reviewer finished the release review. One agent is waiting for you.\nSKIP_APP_TASK {\"version\":1}"
        }
        return "I can start an agent for that. Which machine should it run on?"
    }
}
#endif
