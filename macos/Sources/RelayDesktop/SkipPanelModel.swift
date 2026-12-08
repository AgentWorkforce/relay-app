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
    static let settingDetail = "Home shows your direct messages with Skip on Agent Relay: the same conversation as in Skip and on your other devices. What you send there goes to Skip as you. On a call with Skip (macOS), what Home shows, your current work, machines and live agents, goes to Agent Relay Cloud with each question you ask out loud."
    /// The setting's detail on a stable build, where Skip asks about Home
    /// (`docs/beta-features.md`).
    static let settingDetailStable = "Skip summarizes the page you're on and answers questions about it. What the page shows, including a session's latest transcript lines and tool calls, goes to Agent Relay Cloud, even for sessions you don't upload."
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

/// Skip in the app, through the core's `skip_panel.*`: whether it is on,
/// and Home's conversation with Skip, the person's direct messages with it
/// on Agent Relay (`sendDirect`, `SkipDirect`). The page conversations
/// below (`show`, `summarize`, `ask`) are the side panel's, which Home no
/// longer uses: each page keeps its own while the app runs; nothing is saved.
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
    /// Home's composer: a message to Skip in the person's direct messages.
    /// Nothing the page conversation or a call does reaches it.
    var draft = ""
    /// The page conversation's own composer (`SkipPanelView`): its typed
    /// questions, and one taken back when the connection drops. Never Home's
    /// direct-message draft, so a call's words never become a message.
    var pageDraft = ""
    /// Home's conversation with Skip: what the relay does not list yet.
    private(set) var direct = SkipDirect()
    /// Why the last send to Skip was refused.
    private(set) var directError: String?
    /// Whether a page shown is summarized on its own. Home's conversation
    /// is the direct messages with Skip, so Home is not: its page is kept
    /// only for calls, which ask about it when the person speaks. A stable
    /// build, which has neither, summarizes it (`MainWindowView`).
    @ObservationIgnored var summarizesPages = false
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
    /// A call with Skip about the page shown.
    let call: SkipCallModel

    init(client: CoreClient, defaults: UserDefaults = .standard, call: SkipCallServices? = nil) {
        self.client = client
        self.defaults = defaults
        self.call = SkipCallModel(services: call ?? .live(client))
        layout = defaults.string(forKey: Self.layoutKey).flatMap(SkipPanelLayout.init(rawValue:)) ?? .expanded
        self.call.ask = { [weak self] text, partial in
            guard let self else { throw CancellationError() }
            return try await self.askSpoken(text, partial: partial)
        }
        self.call.history = { [weak self] in self?.earlierTurns() ?? [] }
    }

    var isEnabled: Bool { state?.enabled ?? false }
    var thread: SkipPageThread? { page.flatMap { threads[$0.key] } }
    var isAsking: Bool { thread?.asking ?? false }
    var canAsk: Bool {
        page != nil && !isAsking && !pageDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Reads whether the panel is on for `identity`, and keeps reading it.
    func run(identity: String) async {
        if identity != self.identity {
            // A call never carries on as someone else.
            if !self.identity.isEmpty, call.isOnCall {
                Task { await call.end(because: SkipVoiceCopy.identityChanged) }
            }
            self.identity = identity
            threads = [:]
            draft = ""
            pageDraft = ""
            error = nil
            direct.follow(identity)
            directError = nil
            // The page shown is read again for whoever is signed in now.
            scheduleSummary()
        }
        while !Task.isCancelled {
            if let loaded = try? await client.skipPanelState(), identity == self.identity {
                let turnedOn = loaded.enabled && !(state?.enabled ?? false)
                state = loaded
                if turnedOn { scheduleSummary() }
                await call.refreshAvailability()
            }
            try? await Task.sleep(for: .seconds(30))
        }
    }

    /// The core connection changed. Conversations and the drafts are kept;
    /// whatever was being asked is let go: a question goes back into the
    /// page's own composer (never Home's direct-message draft), and the
    /// page's summary is asked again where pages are summarized.
    func connectionChanged() {
        generation += 1
        // A call's questions go through the core: one that was lost ends the
        // call, as another account does, rather than carry on half-heard.
        if call.isOnCall {
            Task { await call.end(because: SkipVoiceCopy.lost) }
        }
        summaryTask?.cancel()
        retryTask?.cancel()
        for key in threads.keys where threads[key]?.asking == true {
            threads[key]?.asking = false
            if threads[key]?.turns.last?.role == "user", let question = threads[key]?.turns.popLast() {
                if key == page?.key, pageDraft.isEmpty { pageDraft = question.content }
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

    /// Asks for the page's summary once it has rested, when pages are
    /// summarized and Skip has not summarized this page, or summarized it a
    /// while ago and it has changed since.
    private func scheduleSummary() {
        summaryTask?.cancel()
        // Not the saved layout: nothing shows the side panel or changes its
        // layout any more, so a `.collapsed` one would stop every summary
        // for good. GTK has no such check either.
        guard summarizesPages, isEnabled, let page else { return }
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

    /// Asks the page composer's draft, or `question`, about this page.
    func ask(_ question: String? = nil) async {
        let text = (question ?? pageDraft).trimmingCharacters(in: .whitespacesAndNewlines)
        guard page != nil, !text.isEmpty, !isAsking else { return }
        let identity = self.identity
        let generation = self.generation
        if question == nil { pageDraft = "" }
        do {
            _ = try await send(text)
        } catch {
            // A failed question goes back in the composer, for the same
            // person on the same connection.
            if question == nil, identity == self.identity, generation == self.generation, pageDraft.isEmpty {
                pageDraft = text
            }
        }
    }

    /// Asks `text`, spoken on a call, about this page, as a typed question
    /// is asked: it and the answer join the page's conversation and the
    /// answer's actions run. `partial` is told the answer so far as Skip
    /// writes it, when the core reads it that way. The answer's words, to be
    /// said.
    func askSpoken(_ text: String, partial: @escaping @MainActor (String) -> Void = { _ in }) async throws -> String {
        guard page != nil else { throw SkipCallError(SkipVoiceCopy.pageGone) }
        guard !isAsking else { throw SkipCallError(SkipVoiceCopy.busy) }
        return try await send(text, spoken: true, partial: partial).message
    }

    /// The page's summary and its questions and answers, oldest first.
    func earlierTurns() -> [SkipTurn] {
        guard let thread else { return [] }
        return (thread.summary.map { [SkipTurn(content: $0, role: "assistant")] } ?? []) + thread.turns
    }

    /// Asks `text` about the page shown and keeps the exchange on that page.
    /// `spoken`: asked on a call, so Skip is asked for a sentence or two to say.
    /// `partial`: told the answer so far as Skip writes it.
    private func send(
        _ text: String, spoken: Bool = false, partial: (@MainActor (String) -> Void)? = nil
    ) async throws -> SkipAnswer {
        guard let page else { throw SkipCallError(SkipPanelCopy.noPage) }
        let identity = self.identity
        let generation = self.generation
        var thread = threads[page.key] ?? SkipPageThread(text: page.text)
        let earlier = earlierTurns()
        thread.turns.append(SkipTurn(content: text, role: "user"))
        thread.suggestions = []
        thread.asking = true
        thread.error = nil
        threads[page.key] = thread
        do {
            let params = SkipAskParams(
                page: SkipPage(text: page.text, title: page.title), question: text, spoken: spoken, turns: earlier
            )
            let answer = if let partial, client.offers(CoreMethod.skipPanelAskStream) {
                try await streamed(params, partial: partial)
            } else {
                try await client.skipPanelAsk(params)
            }
            // A call hung up while Skip answered: nothing is added or run.
            try Task.checkCancellation()
            guard generation == self.generation else { throw SkipCallError(SkipVoiceCopy.lost) }
            guard identity == self.identity else { throw SkipCallError(SkipVoiceCopy.identityChanged) }
            threads[page.key]?.turns.append(SkipTurn(content: answer.message, role: "assistant"))
            threads[page.key]?.suggestions = answer.suggestions
            threads[page.key]?.actions = []
            threads[page.key]?.asking = false
            // The person asked: Skip's actions run now, in order, and each
            // is noted on the page it was asked from.
            for action in answer.actions { run(action, from: page.key) }
            return answer
        } catch {
            // A changed connection already took the question back.
            if identity == self.identity, generation == self.generation {
                threads[page.key]?.turns.removeLast()
                threads[page.key]?.asking = false
                if !(error is CancellationError) { threads[page.key]?.error = error.localizedDescription }
            }
            throw error
        }
    }

    /// Asks `params` with the answer read as Skip writes it: `partial` is
    /// told the answer so far each time there is more. A failed or cancelled
    /// read stops the question at the core.
    private func streamed(_ params: SkipAskParams, partial: @MainActor (String) -> Void) async throws -> SkipAnswer {
        let id = try await client.skipPanelAskStream(params).id
        var seen = 0
        var text = ""
        do {
            while true {
                try Task.checkCancellation()
                let read = try await client.skipPanelAskRead(SkipAskReadParams(id: id, seen: seen))
                try Task.checkCancellation()
                if let answer = read.answer { return answer }
                seen = max(seen, read.seq)
                if read.text != text {
                    text = read.text
                    partial(text)
                }
            }
        } catch {
            // Its own task, since this one may be the one cancelled: a
            // hung-up call's question is stopped at the core too.
            let client = client
            Task { _ = try? await client.skipPanelAskCancel(SkipAskCancelParams(id: id)) }
            throw error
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

    // MARK: Home's conversation with Skip

    /// Whether the draft can go to Skip: the panel is on, the conversation
    /// has been read (so a lost send can be matched to what it lists), and
    /// no send is on its way.
    func canSendDirect(listed: [DirectMessage]?) -> Bool {
        isEnabled && listed != nil && !direct.isSending
            && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Sends the draft to Skip as the signed-in person, in their direct
    /// messages with Skip. A refused send puts the text back; one lost on
    /// the way stays, marked as not confirmed, and is never sent again on
    /// its own. An answer for someone signed in before lands nowhere.
    func sendDirect(relay: RelayModel) async {
        guard isEnabled, relay.shownHistory(at: SkipDirect.endpoint) != nil,
              let expect = relay.messagingOwner, let token = direct.begin(draft) else { return }
        let owner = identity
        let account = relay.sendAccountToken
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = ""
        directError = nil
        let current = { owner == self.identity && account == relay.sendAccountToken }
        do {
            // The core sends only as `expect`: one made just before an
            // account switch is refused, never sent as the next account.
            let sent = try await client.messagesSend(
                SendParams(address: nil, expect: expect, text: text, to: SkipDirect.endpoint)
            )
            // The send is settled for its owner (`answered` drops another
            // owner's), so a later send is never held back; what it reads
            // and shows waits for the same account.
            _ = direct.answered(token, owner: owner, .sent(sent.messageId))
            guard current() else { return }
            await relay.refreshConversation(SkipDirect.endpoint)
            guard current() else { return }
            if let listed = relay.shownHistory(at: SkipDirect.endpoint)?.messages { readDirect(listed) }
        } catch let error as CoreError where SkipDirect.neverSent(kind: error.kind) {
            let back = direct.answered(token, owner: owner, .rejected)
            guard current() else { return }
            // Back in the box, before anything typed since: nothing lost.
            if let back { draft = SkipDirect.restored(back, into: draft) }
            directError = error.message
        } catch {
            _ = direct.answered(token, owner: owner, .unknown)
        }
    }

    /// A read of the conversation with Skip listed `listed`.
    func readDirect(_ listed: [DirectMessage]) {
        direct.read(listed, owner: identity)
    }

    /// The person chose to send a lost message again: its text goes to the
    /// composer, before anything already typed there, to send by hand.
    func retractDirect(_ token: Int) {
        guard let text = direct.retract(token) else { return }
        draft = SkipDirect.restored(text, into: draft)
    }

    /// The person dismissed a lost message: it may have reached Skip, and
    /// is not sent again.
    func dismissDirect(_ token: Int) {
        _ = direct.retract(token)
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

/// A call's failure, in words for the person.
struct SkipCallError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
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
