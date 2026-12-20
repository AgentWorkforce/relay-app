import Foundation
import Observation
import RelayDesktopCore

/// How the Skip panel sits in the window: a narrow rail, a column beside the
/// page, or the whole window. `gtk/src/ui/skip_panel.rs` keeps the same three.
enum SkipPanelLayout: String, CaseIterable {
    case collapsed, expanded, fullWindow = "full_window"
}

/// The words the Skip panel shows; `gtk/src/models/skip_panel.rs` has the same.
enum SkipPanelCopy {
    static let title = "Skip"
    static let settingTitle = "Skip panel (preview)"
    static let settingDetail = "Skip summarizes the page you're on and answers questions about it. What the page shows, including a session's latest transcript lines and tool calls, goes to Agent Relay Cloud, even for sessions you don't upload."
    static let settingKey = "skip_panel"
    static let environmentOn = "Turned on by AGENT_RELAY_SKIP_CHAT."
    static let environmentOff = "Turned off by AGENT_RELAY_SKIP_CHAT."
    static let collapse = "Collapse Skip"
    static let expand = "Open Skip"
    static let fullWindow = "Fill the window"
    static let exitFullWindow = "Back beside the page"
    static let refresh = "Summarize this page again"
    static let placeholder = "Ask Skip about this page"
    static let send = "Ask"
    static let onThisPage = "On this page"
    static let reading = "Skip is reading this page…"
    static let thinking = "Skip is thinking…"
    static let noPage = "Open a page and Skip will summarize it here."
    static let you = "You"
    static let skip = "Skip"
    static let suggestionsTitle = "Ask next"
    static let actionsTitle = "Skip can open"
    static let notFound = "Skip could not find that session here."

    /// What a button for `action` says, when Skip gave no words.
    static func label(_ action: SkipAppAction) -> String {
        if let label = action.label, !label.isEmpty { return label }
        switch action.kind {
        case .openSessions: return "Open sessions"
        case .openSession: return "Open the session"
        case .searchSessions: return "Search sessions for “\(action.query ?? "")”"
        case .openSettings:
            return "Open Settings › \(action.pane.flatMap(SettingsPane.init(rawValue:))?.title ?? "")"
        case .sessionDetails: return action.show == false ? "Hide session details" : "Show session details"
        case .panel:
            switch action.layout {
            case "collapsed": return "Collapse Skip"
            case "full_window": return "Fill the window with Skip"
            default: return "Show Skip beside the page"
            }
        }
    }

    /// The line left in the conversation after Skip did `action`.
    static func done(_ action: SkipAppAction) -> String { "Skip: \(label(action))" }

    static let about = "About Skip"
    static let aboutTitle = "Meet Skip"
    static let aboutBody = "Your workspace's engineering manager. It reads the page you're on, flags what needs you, and answers questions."
    static let abilitiesTitle = "What Skip can do"
    static let examplesTitle = "Try asking"

    /// What Skip does, from its published skills, in words for anyone.
    static let abilities: [(symbol: String, title: String, detail: String)] = [
        ("doc.text.magnifyingglass", "Summarize this page", "What's here, what needs you, what's stuck."),
        ("arrow.up.forward.app", "Find your way around", "Opens sessions, searches, and opens Settings for you."),
        ("flag.checkered", "Run projects", "Plans the work, hands it to the right agent, and follows up."),
        ("checkmark.seal", "Approvals", "Approves what it can verify and asks you about the rest."),
        ("chart.bar.doc.horizontal", "Workspace status", "Who's active, what's blocked, what needs you."),
    ]

    static let examples = [
        "What needs my attention here?",
        "Is anything on this page stuck?",
        "What should I do next?",
    ]
}

/// What the window shows, described for Skip. `key` names the page (a
/// different key is a different conversation); `text` is what is on it.
struct SkipPageSnapshot: Equatable {
    let key: String
    let title: String
    let text: String
    /// What the page shows without the clock: the sessions list's "updated
    /// 5m ago" ages as absolute times. A summary is asked again only when
    /// this changes, not as time passes on an idle page.
    let basis: String

    init(key: String, title: String, text: String, basis: String? = nil) {
        self.key = key
        self.title = title
        self.text = text
        self.basis = basis ?? text
    }
}

/// One page's conversation: Skip's summary, then questions and answers.
struct SkipPageThread {
    var text: String
    /// The page's `basis` when it was last asked about.
    var basis = ""
    var summary: String?
    var summarizedAt: Date?
    var turns: [SkipTurn] = []
    var suggestions: [String] = []
    /// What Skip offers to open, from a summary: the person clicks.
    var actions: [SkipAppAction] = []
    /// What Skip did in the app, under its answers.
    var done: [String] = []
    var asking = false
    var error: String?
    /// First summaries that failed in a row, and when the last one did:
    /// a failed first summary is tried again on a backoff.
    var failures = 0
    var failedAt: Date?
}

/// Skip on the page the person is looking at, through the core's
/// `skip_panel.*`: it summarizes each page as it opens, points out what
/// needs the person, and answers questions about it. Each page keeps its
/// own conversation while the app runs; nothing is saved.
@MainActor
@Observable
final class SkipPanelModel {
    static let layoutKey = "skipPanelLayout"
    /// How long a page rests before Skip is asked about it, so passing
    /// through pages asks nothing.
    static let settle: Duration = .milliseconds(1200)
    /// A page whose contents changed is summarized again after this long.
    static let staleAfter: TimeInterval = 5 * 60
    /// A failed first summary is tried again after this long, doubling with
    /// each failure in a row up to `staleAfter`; as on Linux and Windows.
    static let retryFirst: TimeInterval = 30

    static func retryAfter(failures: Int) -> TimeInterval {
        min(retryFirst * pow(2, Double(min(max(failures - 1, 0), 8))), staleAfter)
    }

    private(set) var state: SkipPanelState?
    var draft = ""
    private(set) var isSettingPending = false
    /// The core's sentence for the last failed setting change.
    private(set) var error: String?
    private(set) var page: SkipPageSnapshot?
    private(set) var threads: [String: SkipPageThread] = [:]
    var layout: SkipPanelLayout {
        didSet {
            defaults.set(layout.rawValue, forKey: Self.layoutKey)
            if layout != .collapsed { scheduleSummary() }
        }
    }

    /// The latest transcript lines of the session shown, by its row id.
    private(set) var transcript: (id: String, entries: [LocalTranscriptEntry])?
    @ObservationIgnored private let client: CoreClient
    @ObservationIgnored private let defaults: UserDefaults
    /// Whose pages these are; a change forgets every conversation.
    @ObservationIgnored private var identity = ""
    @ObservationIgnored private var summaryTask: Task<Void, Never>?
    @ObservationIgnored private var retryTask: Task<Void, Never>?
    /// Bumped when the core connection changes: an answer to a request from
    /// before is dropped, and the conversations themselves are kept.
    @ObservationIgnored private var generation = 0
    /// Runs one of Skip's app actions; false when it could not.
    @ObservationIgnored var perform: (SkipAppAction) -> Bool = { _ in false }

    init(client: CoreClient, defaults: UserDefaults = .standard) {
        self.client = client
        self.defaults = defaults
        layout = defaults.string(forKey: Self.layoutKey).flatMap(SkipPanelLayout.init(rawValue:)) ?? .expanded
    }

    var isEnabled: Bool { state?.enabled ?? false }
    var thread: SkipPageThread? { page.flatMap { threads[$0.key] } }
    var isAsking: Bool { thread?.asking ?? false }
    var canAsk: Bool {
        page != nil && !isAsking && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Reads whether the panel is on for `identity`, and keeps reading it.
    func run(identity: String) async {
        if identity != self.identity {
            self.identity = identity
            threads = [:]
            draft = ""
            error = nil
            // The page shown is read again for whoever is signed in now.
            scheduleSummary()
        }
        while !Task.isCancelled {
            if let loaded = try? await client.skipPanelState(), identity == self.identity {
                let turnedOn = loaded.enabled && !(state?.enabled ?? false)
                state = loaded
                if turnedOn { scheduleSummary() }
            }
            try? await Task.sleep(for: .seconds(30))
        }
    }

    /// The core connection changed. Conversations and the draft are kept;
    /// whatever was being asked is let go: a question goes back into the
    /// draft and the page's summary is asked again.
    func connectionChanged() {
        generation += 1
        summaryTask?.cancel()
        retryTask?.cancel()
        for key in threads.keys where threads[key]?.asking == true {
            threads[key]?.asking = false
            if threads[key]?.turns.last?.role == "user", let question = threads[key]?.turns.popLast() {
                if key == page?.key, draft.isEmpty { draft = question.content }
            }
        }
        scheduleSummary()
    }

    /// The window now shows `snapshot`.
    func show(_ snapshot: SkipPageSnapshot) {
        guard snapshot != page else { return }
        page = snapshot
        scheduleSummary()
    }

    /// The transcript view's latest lines for the session `id`.
    func transcriptShown(id: String, entries: [LocalTranscriptEntry]) {
        transcript = (id, Array(entries.suffix(SkipPageDescriber.transcriptLines * 2)))
    }

    /// Asks for the page's summary once it has rested, when the panel is
    /// open and Skip has not summarized this page, or summarized it a while
    /// ago and it has changed since.
    private func scheduleSummary() {
        summaryTask?.cancel()
        guard isEnabled, layout != .collapsed, let page else { return }
        if let thread = threads[page.key] {
            guard !thread.asking else { return }
            // Time passing alone is no change: only what the page shows counts.
            let changed = thread.basis != page.basis
            if thread.summary == nil {
                if thread.error != nil {
                    // A failed first summary is tried again when the page
                    // changes, or once its backoff has passed.
                    let due = thread.failedAt.map {
                        Date().timeIntervalSince($0) >= Self.retryAfter(failures: thread.failures)
                    } ?? false
                    guard changed || due else { return }
                }
            } else {
                let stale = thread.summarizedAt.map { Date().timeIntervalSince($0) > Self.staleAfter } ?? false
                guard stale && changed else { return }
            }
        }
        summaryTask = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            await self?.summarize()
        }
    }

    /// Asks Skip for this page's summary now.
    func summarize() async {
        guard let page, isEnabled else { return }
        let identity = self.identity
        let generation = self.generation
        var thread = threads[page.key] ?? SkipPageThread(text: page.text)
        guard !thread.asking else { return }
        thread.text = page.text
        thread.basis = page.basis
        thread.asking = true
        thread.error = nil
        threads[page.key] = thread
        do {
            let answer = try await client.skipPanelAsk(SkipAskParams(page: SkipPage(text: page.text, title: page.title)))
            guard identity == self.identity, generation == self.generation else { return }
            // A new summary keeps the page's questions and answers below it.
            // A summary only offers to go somewhere: nothing moves unasked.
            var updated = threads[page.key] ?? SkipPageThread(text: page.text)
            updated.text = page.text
            updated.basis = page.basis
            updated.summary = answer.message
            updated.summarizedAt = Date()
            updated.failures = 0
            updated.failedAt = nil
            updated.suggestions = answer.suggestions
            updated.actions = answer.actions
            updated.asking = false
            threads[page.key] = updated
        } catch {
            guard identity == self.identity, generation == self.generation else { return }
            threads[page.key]?.asking = false
            threads[page.key]?.error = error.localizedDescription
            if threads[page.key]?.summary == nil {
                let failures = (threads[page.key]?.failures ?? 0) + 1
                threads[page.key]?.failures = failures
                threads[page.key]?.failedAt = Date()
                // Tried again on its backoff while the page stays shown.
                retryTask?.cancel()
                retryTask = Task { [weak self] in
                    try? await Task.sleep(for: .seconds(Self.retryAfter(failures: failures)))
                    guard !Task.isCancelled else { return }
                    self?.scheduleSummary()
                }
            }
        }
    }

    /// Asks the draft, or `question`, about this page.
    func ask(_ question: String? = nil) async {
        let text = (question ?? draft).trimmingCharacters(in: .whitespacesAndNewlines)
        guard let page, !text.isEmpty, !isAsking else { return }
        let identity = self.identity
        let generation = self.generation
        if question == nil { draft = "" }
        var thread = threads[page.key] ?? SkipPageThread(text: page.text)
        let earlier = (thread.summary.map { [SkipTurn(content: $0, role: "assistant")] } ?? []) + thread.turns
        thread.turns.append(SkipTurn(content: text, role: "user"))
        thread.suggestions = []
        thread.asking = true
        thread.error = nil
        threads[page.key] = thread
        do {
            let answer = try await client.skipPanelAsk(SkipAskParams(
                page: SkipPage(text: page.text, title: page.title), question: text, turns: earlier
            ))
            guard identity == self.identity, generation == self.generation else { return }
            threads[page.key]?.turns.append(SkipTurn(content: answer.message, role: "assistant"))
            threads[page.key]?.suggestions = answer.suggestions
            threads[page.key]?.actions = []
            threads[page.key]?.asking = false
            // The person asked: Skip's actions run now, in order, and each
            // is noted on the page it was asked from.
            for action in answer.actions { run(action, from: page.key) }
        } catch {
            guard identity == self.identity, generation == self.generation else { return }
            threads[page.key]?.turns.removeLast()
            threads[page.key]?.asking = false
            threads[page.key]?.error = error.localizedDescription
            if question == nil, draft.isEmpty { draft = text }
        }
    }

    /// Runs one of Skip's actions, from a button or an answer.
    func run(_ action: SkipAppAction, from key: String? = nil) {
        let key = key ?? page?.key
        let ran = perform(action)
        guard let key else { return }
        threads[key]?.done.append(ran ? SkipPanelCopy.done(action) : SkipPanelCopy.notFound)
        if ran { threads[key]?.actions.removeAll { $0 == action } }
    }

    func setEnabled(_ enabled: Bool) async {
        guard !isSettingPending else { return }
        isSettingPending = true
        defer { isSettingPending = false }
        error = nil
        do {
            state = try await client.skipPanelSetEnabled(SkipEnabledParams(enabled: enabled))
            if enabled { scheduleSummary() }
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// What each page shows, as text for Skip. GTK describes its pages the same
/// way (`gtk/src/models/skip_panel.rs`).
enum SkipPageDescriber {
    static let sessionRows = 60
    static let transcriptLines = 40
    static let lineChars = 600

    static func sessions(_ rows: [LocalSessionRow], search: String, now: Date = Date()) -> SkipPageSnapshot {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        var lines = ["Sessions on this computer\(query.isEmpty ? "" : " matching “\(query)”"): \(rows.count) listed."]
        var basis = lines
        for row in rows.prefix(sessionRows) {
            var facts = [row.source]
            if !row.project.isEmpty { facts.append("project \(row.project)") }
            if let relay = row.relay { facts.append(relay.live ? "running, on the relay" : "not running") }
            var stable = facts
            if let updated = row.updatedAt {
                facts.append("updated \(relative(updated, now: now))")
                stable.append("updated at \(Int64(updated.timeIntervalSince1970 * 1000))")
            }
            lines.append("- \(clip(row.title)) (\(facts.joined(separator: ", "))) [id: \(row.id)]")
            basis.append("- \(clip(row.title)) (\(stable.joined(separator: ", "))) [id: \(row.id)]")
        }
        if rows.count > sessionRows {
            lines.append("…and \(rows.count - sessionRows) more.")
            basis.append(lines.last!)
        }
        return SkipPageSnapshot(
            key: "sessions|\(query)", title: "Sessions",
            text: lines.joined(separator: "\n"), basis: basis.joined(separator: "\n")
        )
    }

    static func session(_ row: LocalSessionRow, entries: [LocalTranscriptEntry]) -> SkipPageSnapshot {
        var lines = ["Session: \(clip(row.title)) [id: \(row.id)]", "Harness: \(row.source)"]
        if !row.project.isEmpty { lines.append("Project: \(row.project)") }
        if let relay = row.relay { lines.append(relay.live ? "Status: running, on the relay" : "Status: not running") }
        let shown = entries.filter { ["text", "tool_use"].contains($0.kind) && !$0.text.isEmpty }
        if shown.isEmpty {
            lines.append(contentsOf: ["", "No transcript lines are shown yet."])
        } else {
            lines.append(contentsOf: ["", "Latest transcript lines:"])
            for entry in shown.suffix(transcriptLines) {
                let who = entry.kind == "tool_use" ? "tool" : entry.role
                lines.append("[\(who)] \(clip(entry.text))")
            }
        }
        return SkipPageSnapshot(key: "session|\(row.id)", title: row.title, text: lines.joined(separator: "\n"))
    }

    /// The Chat page with no session chosen; the same words as on Linux
    /// and Windows (`CHAT_TITLE`, `CHAT_SUBTITLE`).
    static let chat = SkipPageSnapshot(key: "chat", title: "Chat", text: "Chat: Every agent on this computer.")

    /// The Chat page: a session chosen there is described as on Sessions,
    /// with the transcript lines its reader shows; otherwise the page
    /// itself, as on Linux and Windows.
    static func chatPage(
        selected: ChatAgent.ID?, rows: [LocalSessionRow],
        transcript: (id: String, entries: [LocalTranscriptEntry])?
    ) -> SkipPageSnapshot {
        guard case .local(let id)? = selected, let row = rows.first(where: { $0.id == id }) else { return chat }
        return session(row, entries: transcript?.id == row.id ? transcript?.entries ?? [] : [])
    }

    static func agents() -> SkipPageSnapshot {
        SkipPageSnapshot(key: "agents", title: "Agents",
                         text: "Agents: each orchestrator with the agents it spawned and their Relay tasks.")
    }

    static func settings(_ pane: SettingsPane) -> SkipPageSnapshot {
        let detail = pane.subtitle.isEmpty ? "" : ": \(pane.subtitle)"
        return SkipPageSnapshot(
            key: "settings|\(pane.rawValue)", title: "Settings › \(pane.title)",
            text: "Settings › \(pane.title)\(detail)"
        )
    }

    private static func clip(_ text: String) -> String {
        let flat = text.replacingOccurrences(of: "\n", with: " ")
        return flat.count <= lineChars ? flat : String(flat.prefix(lineChars)) + "…"
    }

    private static func relative(_ date: Date, now: Date) -> String {
        let minutes = Int(now.timeIntervalSince(date) / 60)
        if minutes < 1 { return "just now" }
        if minutes < 60 { return "\(minutes)m ago" }
        if minutes < 24 * 60 { return "\(minutes / 60)h ago" }
        return "\(minutes / (24 * 60))d ago"
    }
}
