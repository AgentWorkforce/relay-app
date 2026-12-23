#if DEBUG
import Foundation

/// Only synthetic responses, enabled by the UI-test launch flags.
enum AgentSessionLogFixture {
    static var enabled: Bool {
        RelayUITestFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestAgentLog")
    }
    static var missingTranscript: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestAgentLogUnshared")
    }
    /// `-RelayUITestAgentLogPerson`: Sam Lee, a person in the workspace,
    /// also wrote to the builder, and the builder's software accepted it.
    /// That receipt is Sam's to follow, so the log shows none.
    static var personThread: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestAgentLogPerson")
    }
    static let observed = Date()
    private static var reads = 0

    static func response(_ path: String) -> Any? {
        guard enabled else { return nil }
        if let response = SessionLogFixture.relay(path) { return response }
        if path == "/dm/conversations" { return [JSONObject]() }
        if path == "/dm/conversations/all" {
            return [["id": "fixture-agent-thread", "participants": ["builder", "scout"]],
                    ["id": "fixture-unrelated-thread", "participants": ["someone", "other"]]]
                + (personThread ? [["id": "fixture-person-thread", "participants": ["builder", "sam-lee"]]] : []) as [JSONObject]
        }
        if personThread, path.hasPrefix("/dm/conversations/fixture-person-thread/messages") {
            return [message("relay-person-1", sender: "sam-lee", text: "Can you pause the rollout?", offset: 4)]
        }
        if path.hasPrefix("/dm/conversations/fixture-agent-thread/messages") {
            reads += 1
            var rows = [message("relay-2", sender: "builder", text: "I checked the lock behavior.", offset: 2),
                        message("relay-1", sender: "scout", text: "Please check the deployment receipts.", offset: 1)]
            if reads > 1 { rows.insert(message("relay-3", sender: "scout", text: "The latest receipt arrived.", offset: 3), at: 0) }
            return rows
        }
        // The scout read the builder's message; the builder's software took
        // the scout's first one. The live third message has no evidence.
        let sent = { (minutes: Double) in observed.addingTimeInterval(minutes * 60).ISO8601Format() }
        if path == "/messages/relay-2/deliveries" {
            return RelayUITestFixture.deliveries("relay-2", to: "scout", agentID: "fixture-scout", accepted: sent(1), consumed: sent(3))
        }
        if personThread, path == "/messages/relay-person-1/deliveries" {
            return RelayUITestFixture.deliveries("relay-person-1", to: "builder", agentID: "fixture-builder",
                                                 accepted: sent(1), consumed: nil)
        }
        if path == "/messages/relay-1/deliveries" {
            return RelayUITestFixture.deliveries("relay-1", to: "builder", agentID: "fixture-builder", accepted: sent(1), consumed: nil)
        }
        if path.hasPrefix("/console/messages?") {
            return [["id": "log-1", "message_id": "relay-channel-1", "agent_id": "fixture-builder",
                     "channel_name": "launch", "delivery_kind": "channel", "text": "Posted the verification summary.",
                     "created_at": observed.ISO8601Format()]] as [JSONObject]
        }
        return nil
    }

    private static func message(_ id: String, sender: String, text: String, offset: Double) -> JSONObject {
        ["id": id, "agent_name": sender, "text": text, "created_at": observed.addingTimeInterval(offset).ISO8601Format()]
    }
}
#endif
