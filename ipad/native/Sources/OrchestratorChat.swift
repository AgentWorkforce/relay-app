import Foundation
import Combine

/// Skip's Cloud contract. Provider API keys stay on the server; the transport
/// authenticates as the signed-in person, just like desktop Cloud chat.
enum OrchestratorChat {
    struct Reference: Decodable, Equatable {
        let sessionId: String
        let source: String?
        let title: String?
    }
    struct Action: Decodable, Equatable, Identifiable {
        let id: String
        let type: String
        let agentId: String
        let message: String
    }
    struct Reply: Decodable, Equatable {
        let message: String
        let references: [Reference]
        let actions: [Action]

        init(message: String, references: [Reference] = [], actions: [Action] = []) {
            self.message = message; self.references = references; self.actions = actions
        }
        init(from decoder: Decoder) throws {
            let fields = try decoder.container(keyedBy: CodingKeys.self)
            message = try fields.decode(String.self, forKey: .message)
            references = try fields.decodeIfPresent([Reference].self, forKey: .references) ?? []
            actions = try fields.decodeIfPresent([Action].self, forKey: .actions) ?? []
            guard !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw Failure.invalidReply
            }
        }
        private enum CodingKeys: String, CodingKey { case message, references, actions }
    }
    struct Turn: Identifiable, Equatable {
        let id = UUID()
        let role: String
        let content: String
        var references: [Reference] = []
        var actions: [Action] = []
    }
    struct Agent: Encodable, Equatable {
        let id: String
        let name: String
        let status: String
        let sessionId: String?
        let source: String?
    }
    struct Project: Encodable {
        struct Session: Encodable {
            let sessionId: String
            let source: String
            let title: String
            let state: String
            let agentId: String?
        }
        let name: String
        let state: String
        let summary: String
        let sessions: [Session]
    }
    struct Context {
        var agents: [Agent]
        var projects: [Project]
        var notice: String?

        /// Both inputs are workspace-wide feeds. No machine filter or local
        /// session discovery belongs in a phone's inference briefing.
        static func assemble(roster: [RelayAgent], fleet: [RelayAgent], groups: [SessionWorkGroup],
                             source: (RelayAgent) -> String?) -> Self {
            var agents: [Agent] = []
            var routes: [SessionWorkGroupRef: String] = [:]
            var addresses = Set<String>()
            for agent in roster + fleet where !agent.isHuman && agent.isListed && agent.source != .channel {
                guard !agent.name.isEmpty, agent.name.utf16.count <= 512, agent.id.utf16.count <= 512,
                      addresses.insert(agent.address).inserted else { continue }
                let session = agent.sessionID.isEmpty || agent.sessionID.utf16.count > 512 ? nil : agent.sessionID
                let kind = source(agent).map { clip($0, 128) }
                agents.append(Agent(id: agent.id, name: agent.name,
                                    status: clip(agent.status, 256), sessionId: session, source: kind))
                if let session, let kind {
                    routes[SessionWorkGroupRef(source: kind, sessionId: session)] = agent.id
                }
            }
            let projects = groups.prefix(40).map { group in
                Project(name: clip(group.summary ?? "Workspace work group", 200), state: "unknown",
                        summary: clip(group.summary ?? "", 1000), sessions: group.members.prefix(30).compactMap { member in
                    guard !member.session.sessionId.isEmpty, member.session.sessionId.utf16.count <= 512,
                          !member.session.source.isEmpty, member.session.source.utf16.count <= 128 else { return nil }
                    return Project.Session(sessionId: member.session.sessionId, source: member.session.source,
                                           title: clip(member.displayName ?? member.session.sessionId, 512),
                                           state: clip(member.lifecycle, 64), agentId: routes[member.session])
                })
            }
            return Self(agents: agents, projects: projects)
        }
    }
    enum Failure: LocalizedError {
        case signIn, tooLong, invalidReply
        var errorDescription: String? {
            switch self {
            case .signIn: "Sign in again to ask Relay in this workspace."
            case .tooLong: "Keep your request to 12,000 characters or fewer."
            case .invalidReply: "Relay returned an unreadable answer. Try again."
            }
        }
    }
    static func fleet(nodes: [JSONObject], roster: [RelayAgent]) -> [RelayAgent] {
        let sessionIDs = Dictionary(roster.map { ($0.name, $0.sessionID) }, uniquingKeysWith: { first, _ in first })
        return nodes.filter {
            $0["status"] as? String == "online" && $0["live"] as? Bool != false &&
            $0["handlers_live"] as? Bool != false && !(($0["tags"] as? [String] ?? []).contains("direct"))
        }.flatMap { node in
            (node["capabilities"] as? [JSONObject] ?? []).filter { $0["name"] as? String == "relay:live-agents:v1" }.flatMap { capability in
                let metadata = capability["metadata"] as? JSONObject ?? [:]
                return (metadata["names"] as? [String] ?? []).map { name in
                    RelayAgent(fleet: ["name": name, "node": node["name"] as? String ?? "",
                                       "session_id": sessionIDs[name] ?? "", "workerLiveness": "live"])
                }
            }
        }
    }
    static func path(workspaceID: String) throws -> String {
        guard let id = UUID(uuidString: workspaceID) else { throw Failure.signIn }
        return "/workspaces/\(id.uuidString.lowercased())/skip/chat"
    }
    static func clip(_ value: String, _ maximum: Int) -> String {
        guard value.utf16.count > maximum else { return value }
        var result = "", count = 0
        for character in value {
            let size = String(character).utf16.count
            guard count + size <= maximum else { break }
            result.append(character); count += size
        }
        return result
    }
    static func body(turns: [Turn], context: Context, timezone: String = TimeZone.current.identifier) throws -> JSONObject {
        guard let last = turns.last, last.role == "user", !last.content.isEmpty else { throw Failure.invalidReply }
        guard last.content.utf16.count <= 12_000 else { throw Failure.tooLong }
        struct Request: Encodable {
            struct Message: Encodable { let role: String; let content: String }
            let timezone: String
            var messages: [Message]
            var agents: [Agent]
            var projects: [Project]?
        }
        let question = last.content.lowercased()
        func named(_ agent: Agent) -> Bool {
            let pattern = #"(?<![\p{L}\p{N}._-])"# + NSRegularExpression.escapedPattern(for: agent.name.lowercased())
                + #"(?![\p{L}\p{N}._-])"#
            return question.range(of: pattern, options: .regularExpression) != nil
        }
        let sorted = context.agents.enumerated().map { (index: $0.offset, agent: $0.element, named: named($0.element)) }.sorted {
            $0.named == $1.named ? $0.index < $1.index : $0.named
        }.map(\.agent)
        var request = Request(timezone: timezone,
                              messages: turns.suffix(40).map { .init(role: $0.role, content: clip($0.content, 12_000)) },
                              agents: Array(sorted.prefix(100)), projects: context.projects.isEmpty ? nil : Array(context.projects.prefix(40)))
        let encoder = JSONEncoder()
        var data = try encoder.encode(request)
        while data.count > 120_000 {
            if request.projects != nil { request.projects = nil }
            else if request.messages.count > 1 { request.messages.removeFirst() }
            else if !request.agents.isEmpty { request.agents.removeLast() }
            else { throw Failure.tooLong }
            data = try encoder.encode(request)
        }
        return try JSONSerialization.jsonObject(with: data) as! JSONObject
    }
    static func decode(_ response: JSONObject) throws -> Reply {
        do { return try JSONDecoder().decode(Reply.self, from: JSONSerialization.data(withJSONObject: response)) }
        catch { throw Failure.invalidReply }
    }
    static func errorMessage(_ error: Error) -> String {
        if let failure = error as? RelayAPIError {
            switch failure.status {
            case 401, 403: return "Relay could not authorize inference. Sign in again with workspace access."
            case 404, 405: return "Orchestrator inference is unavailable on this server."
            case 429: return "Relay is busy. Wait a moment and try again."
            case 502, 503: return "Orchestrator inference is unavailable. Try again shortly."
            default: break
            }
        }
        if let failure = error as? LocalizedError, let message = failure.errorDescription { return message }
        return "Relay could not complete this request. Check your connection and try again."
    }
}

@MainActor final class OrchestratorConversation: ObservableObject {
    @Published private(set) var turns: [OrchestratorChat.Turn] = []
    @Published private(set) var sending = false
    @Published private(set) var error: String?
    @Published private(set) var contextNotice: String?
    private var generation = UUID()
    private var request: Task<Void, Never>?

    func reset() {
        generation = UUID(); request?.cancel(); request = nil
        turns = []; sending = false; error = nil; contextNotice = nil
    }
    func send(_ text: String, infer: @escaping ([OrchestratorChat.Turn]) async throws -> (OrchestratorChat.Reply, String?)) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !sending, !text.isEmpty else { return }
        guard text.utf16.count <= 12_000 else { error = OrchestratorChat.Failure.tooLong.localizedDescription; return }
        // A failed user turn is retained for an explicit retry, not sent twice.
        if turns.last?.role == "user" { turns.removeLast() }
        turns.append(.init(role: "user", content: text))
        sending = true; error = nil; contextNotice = nil
        let issued = generation, history = turns
        request = Task {
            do {
                let (answer, notice) = try await infer(history)
                guard !Task.isCancelled, generation == issued else { return }
                turns.append(.init(role: "assistant", content: answer.message, references: answer.references, actions: answer.actions))
                if turns.count > 100 { turns.removeFirst(turns.count - 100) }
                contextNotice = notice
            } catch {
                guard !Task.isCancelled, generation == issued else { return }
                self.error = OrchestratorChat.errorMessage(error)
            }
            guard generation == issued else { return }
            sending = false; request = nil
        }
    }
}
