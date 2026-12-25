import Foundation

/// Relay's workspace-authorized message history. This is message coverage,
/// not a substitute for a provider transcript that has never been shared.
struct AgentRelayLog: Equatable {
    struct Message: Equatable {
        let id: String
        let sender: String
        let counterpart: String
        let incoming: Bool
        let text: String
        let date: Date?
        var thread = MessageThreadMetadata()

        /// Whose receipt this message has: the one other party of a direct
        /// message. Nil for a channel post or group message, which has several.
        func recipient(of agent: String) -> String? {
            guard !counterpart.isEmpty, !counterpart.hasPrefix("#") else { return nil }
            return incoming ? agent : counterpart
        }

        /// `recipient(of:)` for a message whose receipt is shown: one the
        /// agent sent, or one sent to it by the signed-in person (`me`) or
        /// by an agent. A direct message another person sent the agent is
        /// theirs to follow and shows none.
        func receiptRecipient(of agent: String, me: String, senderIsOtherPerson: Bool) -> String? {
            guard let recipient = recipient(of: agent) else { return nil }
            if incoming, sender != me, senderIsOtherPerson { return nil }
            return recipient
        }

        var row: SessionEventRow {
            let event = SessionEvent(key: .init(source: "relaycast", machineID: "", kind: "relay_message", eventID: id),
                                     ts: date, kind: "message", actorRole: incoming ? "user" : "assistant", content: text)
            return SessionEventRow(event: event, text: text,
                                   mark: incoming ? .from(sender) : .to(counterpart.isEmpty ? nil : counterpart))
        }
    }

    struct Thread: Equatable {
        let id: String
        let participants: [String]
        var before: String?
        var newest: String?
    }

    var messages: [String: Message] = [:]
    var threads: [String: Thread] = [:]
    var channelBefore: String?
    var channelNewest: String?
    var channelLoaded = false
    var channelsUnavailable = false
    var channelRetryAt: Date?
    var activity: [SessionEvent] = []
    var loaded = false
    var failures = 0
    var denied = false
    var unavailable = false

    var hasOlder: Bool { threads.values.contains { $0.before != nil } || channelBefore != nil }
    var rows: [SessionEventRow] {
        messages.values.sorted { ($0.date ?? .distantPast, $0.id) < ($1.date ?? .distantPast, $1.id) }.map(\.row)
    }

    mutating func observe(_ agent: RelayAgent) {
        guard !agent.activityDoing.isEmpty else { return }
        let identity = agent.sessionID + "|" + (agent.activityUpdatedAt?.ISO8601Format() ?? "") + "|" + agent.activityDoing
        let event = SessionEvent(key: .init(source: "relay_presence", machineID: agent.machine, kind: "activity",
                                           eventID: SessionEventPage.fingerprint(identity)),
                                 ts: agent.activityUpdatedAt, kind: "activity", actorName: agent.name, content: agent.activityDoing)
        guard !activity.contains(where: { $0.key == event.key }) else { return }
        activity.append(event)
    }
}

@MainActor
enum AgentRelayLogReader {
    static let pageSize = 100
    private static let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    static func component(_ value: String) -> String? {
        guard !value.isEmpty, value.count <= 512, value != ".", value != ".." else { return nil }
        return value.addingPercentEncoding(withAllowedCharacters: unreserved)
    }

    static func threadPath(_ id: String, before: String? = nil) -> String? {
        guard let id = component(id) else { return nil }
        return "/dm/conversations/\(id)/messages?limit=\(pageSize)" + cursor(before)
    }

    static func channelPath(_ id: String, before: String? = nil) -> String? {
        guard let id = component(id) else { return nil }
        return "/console/messages?agent_id=\(id)&delivery_kind=channel&limit=\(pageSize)" + cursor(before)
    }

    private static func cursor(_ before: String?) -> String {
        before.flatMap { $0.addingPercentEncoding(withAllowedCharacters: unreserved) }.map { "&before=" + $0 } ?? ""
    }

    /// If more than one page arrived while the phone was away, walk back to
    /// the last seen row before moving the live watermark. A repeated cursor
    /// is refused rather than silently declaring a gap to be synchronized.
    private static func pages(before: String?, previousNewest: String?,
                              path: (String?) -> String?, fetch: (String) async throws -> Any) async throws -> [JSONObject] {
        var cursor = before
        var seen = Set<String>()
        var rows: [JSONObject] = []
        while true {
            try Task.checkCancellation()
            guard let route = path(cursor), let page = try await fetch(route) as? [JSONObject] else {
                throw RelayAPIError(message: "Relay message history returned an invalid page")
            }
            guard page.allSatisfy({ ($0["id"] as? String)?.isEmpty == false }) else {
                throw RelayAPIError(message: "Relay message history returned invalid row identities")
            }
            if let cursor, page.count == pageSize, page.last?["id"] as? String == cursor {
                throw RelayAPIError(message: "Relay message history repeated a page")
            }
            rows.append(contentsOf: page)
            guard let previousNewest, page.count == pageSize,
                  !page.contains(where: { $0["id"] as? String == previousNewest }) else { return rows }
            guard let next = page.last?["id"] as? String, seen.insert(next).inserted else {
                throw RelayAPIError(message: "Relay message history repeated a page")
            }
            cursor = next
        }
    }

    /// Lists only the target's conversations before reading their bodies.
    /// Every call uses the existing selected-workspace key, never a target's
    /// agent token or a forged person identity. Paging keeps earlier messages.
    static func read(agent: RelayAgent, previous: AgentRelayLog, older: Bool, now: Date = Date(),
                     fetch: (String) async throws -> Any) async throws -> AgentRelayLog {
        var result = previous
        if !older {
            let raw = try await fetch("/dm/conversations/all")
            guard let list = raw as? [JSONObject] else { throw RelayAPIError(message: "Relay message history returned an invalid page") }
            for item in list {
                guard let participants = item["participants"] as? [String], participants.contains(agent.name),
                      let id = item["id"] as? String, component(id) != nil else { continue }
                let previous = result.threads[id]
                result.threads[id] = .init(id: id, participants: Array(Set(participants)).sorted(),
                                           before: previous?.before, newest: previous?.newest)
            }
        }

        for thread in result.threads.values.sorted(by: { $0.id < $1.id }) {
            if older && thread.before == nil { continue }
            try Task.checkCancellation()
            let page = try await pages(before: older ? thread.before : nil, previousNewest: older ? nil : thread.newest,
                                       path: { threadPath(thread.id, before: $0) }, fetch: fetch)
            for item in page {
                guard let id = item["id"] as? String, !id.isEmpty, let sender = item["agent_name"] as? String,
                      thread.participants.contains(sender), let text = item["text"] as? String, !text.isEmpty else { continue }
                let incoming = sender != agent.name
                let others = thread.participants.filter { $0 != agent.name }
                result.messages[id] = .init(id: id, sender: sender,
                    counterpart: others.count == 1 ? others[0] : "",
                    incoming: incoming, text: text, date: (item["created_at"] as? String).flatMap(SessionEventPage.date),
                    thread: MessageThreadMetadata(item, messageID: id))
            }
            if older || previous.threads[thread.id] == nil {
                result.threads[thread.id]?.before = page.count == pageSize ? page.last?["id"] as? String : nil
            }
            if !older { result.threads[thread.id]?.newest = page.first?["id"] as? String }
        }

        if channelPath(agent.registrationID) != nil,
           !result.channelsUnavailable || result.channelRetryAt.map({ $0 <= now }) == true,
           !older || result.channelBefore != nil {
            do {
                let page = try await pages(before: older ? result.channelBefore : nil,
                    previousNewest: older ? nil : result.channelNewest,
                    path: { channelPath(agent.registrationID, before: $0) }, fetch: fetch)
                for item in page {
                    guard item["agent_id"] as? String == agent.registrationID,
                          item["delivery_kind"] as? String == "channel",
                          let id = item["message_id"] as? String, !id.isEmpty,
                          let channel = item["channel_name"] as? String, !channel.isEmpty,
                          let text = item["text"] as? String, !text.isEmpty else { continue }
                    result.messages[id] = .init(id: id, sender: agent.name, counterpart: "#" + channel, incoming: false,
                        text: text, date: (item["created_at"] as? String).flatMap(SessionEventPage.date),
                        thread: MessageThreadMetadata(item, messageID: id))
                }
                if !older { result.channelNewest = page.first?["id"] as? String }
                if older || !previous.channelLoaded {
                    result.channelBefore = page.count == pageSize ? page.last?["id"] as? String : nil
                }
                result.channelLoaded = true
                result.channelsUnavailable = false
                result.channelRetryAt = nil
            } catch let error as RelayAPIError where [404, 405, 501].contains(error.status ?? 0) {
                result.channelsUnavailable = true
                result.channelRetryAt = now.addingTimeInterval(60)
            }
        }
        result.loaded = true
        result.failures = 0
        result.denied = false
        result.unavailable = false
        return result
    }
}
