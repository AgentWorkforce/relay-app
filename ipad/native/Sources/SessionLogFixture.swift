#if DEBUG
import Foundation

/// Long, deterministic logs; UI controls advance a poll rather than racing a timer.
enum SessionLogFixture {
    static var enabled: Bool { AgentSessionLogFixture.enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestLongLog") }
    static var unshared: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestAgentLogUnshared") }
    static let workspace = "00000000-0000-4000-8000-000000000071"
    static let session = "00000000-0000-4000-8000-000000000072"
    private static var additions = 0
    static func append() { additions += 1 }
    static func text(_ n: Int) -> String { "Session entry \(n)\nSynthetic activity line one.\nSynthetic activity line two." }
    static func events(_ spec: SessionEventsRequest.Spec) async throws -> SessionEventPage {
        if unshared { throw RelayAPIError(message: "Synthetic missing session", status: 404) }
        if spec.cursor == nil { try await Task.sleep(for: .milliseconds(600)) }
        let range = spec.cursor == nil ? Array(101...(140 + additions)) : Array(1...100)
        let rows: [JSONObject] = range.reversed().map {
            ["eventId": "scroll-\($0)", "source": "codex", "machineId": "fixture-mini", "kind": "assistant",
             "actorRole": "assistant", "content": text($0),
             "ts": Date(timeIntervalSince1970: 1_790_000_000 + Double($0)).ISO8601Format()]
        }
        return try SessionEventPage.decode(JSONSerialization.data(withJSONObject: [
            "sessionId": session, "events": rows, "nextCursor": spec.cursor == nil ? "scroll-older" : NSNull()
        ]), sessionID: session)
    }
    static func relay(_ path: String) -> Any? {
        guard enabled else { return nil }
        if path == "/dm/conversations" { return [JSONObject]() }
        if path == "/dm/conversations/all" {
            return unshared ? [["id": "long-thread", "participants": ["builder", "scout"]]] as [JSONObject] : [JSONObject]()
        }
        if path.hasPrefix("/dm/conversations/long-thread/messages") {
            let before = URLComponents(string: "https://example.test" + path)?.queryItems?.first { $0.name == "before" }?.value
            let start: Int
            let end: Int
            if let before, let n = Int(before.replacingOccurrences(of: "long-", with: "")) { end = n - 1; start = max(1, end - 99) }
            else { end = 140 + additions; start = end - 99 }
            guard end >= start else { return [JSONObject]() }
            return (start...end).reversed().map {
                ["id": "long-\($0)", "agent_name": "builder", "text": text($0),
                 "created_at": Date(timeIntervalSince1970: 1_790_000_000 + Double($0)).ISO8601Format()] as JSONObject
            }
        }
        if path.hasPrefix("/console/messages?") { return [JSONObject]() }
        return nil
    }
}
#endif
