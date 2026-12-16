import Foundation

/// Skip, the workspace's orchestrator, as Home asks it. The prototype's home chat
/// (relay-mobile-prototype src/app/index.tsx and src/ui/orchestrator-store.tsx): a
/// question stays on Home with a "Checking…" line under it, then Skip's reply, the
/// requests it points to and an Open Inbox action. Nothing here decides a request.
enum AlphaSkip {
    /// The Skip lead's name on the relay (`gtk/src/models/chat/skip_task.rs`).
    static let leadName = "skip"
    /// The last line of a reply can carry a task card for the desktop apps.
    static let taskPrefix = "SKIP_APP_TASK "
    /// More linked requests than this, and the rest are a tap away in the Inbox.
    static let maxLinked = 3

    /// The cloud Skip lead: the agent named `skip` that runs in Agent Relay
    /// Cloud. An agent of that name on someone's computer is not it.
    static func lead(in roster: [RelayAgent]) -> RelayAgent? {
        roster.first {
            !$0.isHuman && $0.isListed && $0.source == .relay
                && $0.name.caseInsensitiveCompare(leadName) == .orderedSame
                && $0.machine.lowercased() == "cloud"
        }
    }

    // Deduplicate in one pass. A lazy filter can evaluate the same index
    // twice while slicing, so mutating a captured Set there can trap.
    static func chatRoster(_ agents: [RelayAgent], hidden: Set<String>) -> [RelayAgent] {
        var seen = Set<String>()
        var roster = [RelayAgent]()
        for agent in agents {
            guard agent.isListed, !agent.isHuman, !hidden.contains(agent.id),
                  !agent.id.isEmpty, !agent.name.isEmpty,
                  agent.id.utf8.count <= 512, agent.name.utf8.count <= 512,
                  seen.insert(agent.id).inserted else { continue }
            roster.append(agent)
            if roster.count == 100 { break }
        }
        return roster
    }

    /// The prototype's suggestions: a short label, and the full question sent on a tap.
    struct Suggestion: Equatable {
        let label: String
        let symbol: String
        let text: String
    }
    static let suggestions = [
        Suggestion(label: "Summarize today", symbol: "checklist", text: "What did the agents get done today?"),
        Suggestion(label: "Check other machines", symbol: "desktopcomputer", text: "What's running on my other machines?"),
        Suggestion(label: "Find overlaps", symbol: "arrow.triangle.merge", text: "Which agents ran into each other?"),
    ]
    static let askWaiting = Suggestion(label: "Who's waiting for me?", symbol: "arrow.turn.down.right", text: "Who's waiting for me?")
    static let askToday = Suggestion(label: "Summarize today", symbol: "arrow.turn.down.right", text: "What did the agents get done today?")

    /// Whether the question is about what's blocked on the person, as the prototype reads it.
    static func asksWhatsWaiting(_ question: String) -> Bool {
        question.range(of: #"stuck|need|block|wait"#, options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// The prototype's "Checking…" line: what the reply is looking at.
    static func checking(_ question: String, openRequests: Int, sessions: Int) -> String {
        if asksWhatsWaiting(question) { return "Checking \(openRequests) open \(openRequests == 1 ? "request" : "requests")…" }
        if question.range(of: #"ran into|conflict|each other|overlap"#, options: [.regularExpression, .caseInsensitive]) != nil {
            return "Comparing the files \(sessions) \(sessions == 1 ? "agent" : "agents") touched…"
        }
        return "Checking \(sessions) \(sessions == 1 ? "session" : "sessions")…"
    }

    /// A reply as shown: the desktop task line is left out.
    static func visibleReply(_ text: String) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false)
            .filter { !$0.hasPrefix(taskPrefix) }
            .joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The open requests a reply points to: those whose agent it names, or, for
    /// a question about who's waiting, every open one. Urgent first, at most three.
    static func linked(reply: String, question: String, waiting: [OwnerApprovalRequest]) -> [AlphaSkipThread.Linked] {
        let named = waiting.filter { mentions(reply, OwnerApprovalText.visible($0.requester.name)) }
        let chosen = named.isEmpty && asksWhatsWaiting(question) ? waiting : named
        let rank = ["blocking": 0, "urgent": 1]
        return chosen.enumerated()
            .sorted { (rank[$0.element.severity] ?? 2, $0.offset) < (rank[$1.element.severity] ?? 2, $1.offset) }
            .prefix(maxLinked)
            .map { AlphaSkipThread.Linked(id: $0.element.id, title: $0.element.title,
                                          agent: OwnerApprovalText.visible($0.element.requester.name),
                                          kind: $0.element.kind) }
    }

    /// `name` as a whole word in `text`, ignoring case.
    static func mentions(_ text: String, _ name: String) -> Bool {
        let clean = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return false }
        let pattern = #"(?<![\p{L}\p{N}_-])"# + NSRegularExpression.escapedPattern(for: clean) + #"(?![\p{L}\p{N}_-])"#
        return text.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// Skip's reply to the question: its messages after the ones there before it was asked.
    static func reply(in history: [RelayMessage], after baseline: Set<String>, lead: String) -> String? {
        let fresh = history.filter {
            !$0.mine && !baseline.contains($0.id) && $0.sender.caseInsensitiveCompare(lead) == .orderedSame
        }
        let text = fresh.map { visibleReply($0.text) }.filter { !$0.isEmpty }.joined(separator: "\n\n")
        return text.isEmpty ? nil : text
    }
}

/// How the thread reaches Skip. `RelayClient` in the app; a stub in unit tests.
@MainActor protocol AlphaSkipTransport {
    func workspaceChat(_ question: String, history: [AlphaSkipThread.Entry]) async throws -> SkipWorkspaceReply?
    /// One POST of the question. `key` lets the relay recognise a send it already applied.
    func send(_ text: String, to lead: RelayAgent, key: String) async -> Bool
    /// The DM history with Skip, oldest first; empty when there is no thread yet, nil when it could not be read.
    func history(with lead: RelayAgent) async -> [RelayMessage]?
}

extension RelayClient: AlphaSkipTransport {
    #if !RELAY_STAGING
    func workspaceChat(_ question: String, history: [AlphaSkipThread.Entry]) async throws -> SkipWorkspaceReply? { nil }
    #endif
    func send(_ text: String, to lead: RelayAgent, key: String) async -> Bool {
        if case .accepted = await send(text, attachments: [], to: lead, idempotencyKey: key, alerts: false) { return true }
        return false
    }
    func history(with lead: RelayAgent) async -> [RelayMessage]? {
        switch await directHistory(with: lead, startingCall: true) {
        case .messages(let messages): messages
        case .noThread: []
        case .failed: nil
        }
    }
}

/// One Home chat with Skip. It lives above the Home page, so opening the Inbox
/// from a reply and coming back finds the thread as it was. New chat clears it.
@MainActor final class AlphaSkipThread: ObservableObject {
    struct Linked: Identifiable, Equatable {
        let id: String
        let title: String
        let agent: String
        let kind: String
    }
    enum Problem: Equatable {
        /// No cloud Skip lead in this workspace's roster; nothing was sent.
        case noLead
        case chatFailed
        /// The question could not be sent.
        case notSent
        /// Sent, but no reply came within the wait.
        case noReply
    }
    struct Entry: Identifiable, Equatable {
        enum Kind: Equatable {
            case mine
            case reply(linked: [Linked], offersInbox: Bool)
            case problem(Problem)
        }
        let id: String
        let kind: Kind
        let text: String
        /// For a reply or a problem, the question it answers.
        let question: String
        var workspace: SkipWorkspaceReply? = nil
    }

    @Published private(set) var entries: [Entry] = []
    /// What the reply on its way is looking at; nil when nothing is out.
    @Published private(set) var thinking: String?

    var isEmpty: Bool { entries.isEmpty && thinking == nil }
    /// The latest reply's question, for the follow-up under it.
    var lastReply: Entry? {
        guard let last = entries.last, case .reply = last.kind else { return nil }
        return last
    }

    private let pollInterval: Duration
    private let wait: Duration
    private var generation = 0
    private var counter = 0
    /// Skip's message IDs before the question that is out, so a "Check again" reads the same reply.
    private var pendingBaseline: Set<String> = []

    /// The app's thread. UI tests may shorten the wait with `-RelayUITestSkipWaitSeconds`.
    static func forApp() -> AlphaSkipThread {
        #if DEBUG
        if AlphaSkipFixture.enabled, let seconds = AlphaSkipFixture.waitSeconds { return AlphaSkipThread(wait: .seconds(seconds)) }
        #endif
        return AlphaSkipThread()
    }

    init(pollInterval: Duration = .milliseconds(1500), wait: Duration = .seconds(90)) {
        self.pollInterval = pollInterval
        self.wait = wait
    }

    /// Asks Skip in place. Another question waits until this one is answered, as in the prototype.
    func ask(_ raw: String, lead: RelayAgent?, transport: any AlphaSkipTransport,
             waiting: @escaping @MainActor () -> [OwnerApprovalRequest], sessions: Int) async {
        let question = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty, thinking == nil else { return }
        append(.mine, text: question, question: question)
        await run(question, lead: lead, transport: transport, waiting: waiting, sessions: sessions, resend: true)
    }

    /// From a problem: sends the question again, or for a missing reply only reads again.
    func retry(_ entry: Entry, lead: RelayAgent?, transport: any AlphaSkipTransport,
               waiting: @escaping @MainActor () -> [OwnerApprovalRequest], sessions: Int) async {
        guard thinking == nil, case .problem(let problem) = entry.kind, entries.last == entry else { return }
        entries.removeLast()
        await run(entry.question, lead: problem == .chatFailed ? nil : lead, transport: transport, waiting: waiting, sessions: sessions,
                  resend: problem != .noReply)
    }

    /// New chat, sign-out or another workspace: the thread and any reply on its way are dropped.
    func reset() {
        generation += 1
        entries = []
        thinking = nil
        pendingBaseline = []
    }

    private func run(_ question: String, lead: RelayAgent?, transport: any AlphaSkipTransport,
                     waiting: @escaping @MainActor () -> [OwnerApprovalRequest], sessions: Int, resend: Bool) async {
        generation += 1
        let mine = generation
        let current = { [weak self] in self?.generation == mine }
        thinking = AlphaSkip.checking(question, openRequests: waiting().count, sessions: sessions)
        defer { if current() { thinking = nil } }
        func answer(_ text: String, result: SkipWorkspaceReply? = nil) {
            let linked = AlphaSkip.linked(reply: text, question: question, waiting: waiting())
            append(.reply(linked: linked, offersInbox: !linked.isEmpty || AlphaSkip.asksWhatsWaiting(question)),
                   text: text, question: question, result: result)
        }
        guard let lead else {
            // A delayed DM may still arrive. Never replay it through chat.
            guard resend else { return problem(.noReply, question) }
            let history = entries.filter { $0.workspace != nil }
            do {
                let reply = try await transport.workspaceChat(question, history: Array(history.suffix(3)))
                guard current(), !Task.isCancelled else { return }
                guard let reply else { return problem(.noLead, question) }
                answer(reply.text, result: reply)
            } catch {
                if current(), !Task.isCancelled { problem(.chatFailed, question) }
            }
            return
        }
        if resend {
            // What is already there, so an older reply is never taken for this one's.
            guard let before = await transport.history(with: lead), current() else {
                if current() { problem(.notSent, question) }
                return
            }
            pendingBaseline = Set(before.map(\.id))
            let sent = await transport.send(question, to: lead, key: "alpha-skip-\(UUID().uuidString)")
            guard current() else { return }
            guard sent else { return problem(.notSent, question) }
        }
        let deadline = ContinuousClock.now.advanced(by: wait)
        while ContinuousClock.now < deadline {
            try? await Task.sleep(for: pollInterval)
            guard current(), !Task.isCancelled else { return }
            if let history = await transport.history(with: lead), current(),
               let text = AlphaSkip.reply(in: history, after: pendingBaseline, lead: lead.name) {
                answer(text)
                return
            }
        }
        if current() { problem(.noReply, question) }
    }

    private func problem(_ problem: Problem, _ question: String) {
        let text = switch problem {
        case .chatFailed: "Couldn’t get a reply from workspace Skip. Try again."
        case .noLead: "Skip isn't running in this workspace, so your question wasn't sent."
        case .notSent: "Couldn't send this to Skip."
        case .noReply: "Skip hasn't answered yet."
        }
        append(.problem(problem), text: text, question: question)
    }

    private func append(_ kind: Entry.Kind, text: String, question: String, result: SkipWorkspaceReply? = nil) {
        counter += 1
        entries.append(Entry(id: "skip-\(counter)", kind: kind, text: text, question: question, workspace: result))
    }
}
