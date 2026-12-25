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
    static let title = "Orchestrator"
    static let settingTitle = "Orchestrator panel (preview)"
    static let settingDetail = "Ask about the context you choose using Claude or Codex signed in on this computer. Conversations stay in this window and use your local provider account."
    static let settingKey = "skip_panel"
    static let environmentOn = "Turned on by AGENT_RELAY_SKIP_CHAT."
    static let environmentOff = "Turned off by AGENT_RELAY_SKIP_CHAT."
    static let collapse = "Collapse the Orchestrator"
    static let expand = "Open the Orchestrator"
    static let fullWindow = "Fill the window"
    static let exitFullWindow = "Back beside the page"
    static let refresh = "Summarize this page again"
    static let placeholder = "Ask the Orchestrator about this page"
    static let send = "Ask"
    static let onThisPage = "On this page"
    static let reading = "The Orchestrator is reading this page…"
    static let thinking = "The Orchestrator is thinking…"
    static let noPage = "Open a page and the Orchestrator will summarize it here."
    static let you = "You"
    static let inlineOff = "Turn on the Orchestrator in Settings to ask about this."
    static let inlineChanged = "The connection or account changed before the Orchestrator answered. Ask again."
    static let skip = "Orchestrator"
    static let suggestionsTitle = "Ask next"
    static let actionsTitle = "The Orchestrator can open"
    static let notFound = "The Orchestrator could not find that session here."

    /// What a button for `action` says, when Skip gave no words.
    static func label(_ action: SkipAppAction) -> String {
        if let label = action.label, !label.isEmpty { return label }
        switch action.kind {
        case .openSessions: return "Open sessions"
        case .openSession: return "Open the session"
        case .searchSessions: return "Search sessions for “\(action.query ?? "")”"
        case .openSettings:
            return "Open Settings › \(action.pane.flatMap(SettingsPane.named)?.title ?? "")"
        case .sessionDetails: return action.show == false ? "Hide session details" : "Show session details"
        case .panel:
            switch action.layout {
            case "collapsed": return "Collapse the Orchestrator"
            case "full_window": return "Fill the window with the Orchestrator"
            default: return "Show the Orchestrator beside the page"
            }
        }
    }

    /// The line left in the conversation after Skip did `action`.
    static func done(_ action: SkipAppAction) -> String { "Orchestrator: \(label(action))" }

    static let about = "About the Orchestrator"
    static let aboutTitle = "Meet the Orchestrator"
    static let aboutBody = "Your local assistant, powered by Claude or Codex on this computer. It answers questions about the context you choose."
    static let abilitiesTitle = "What the Orchestrator can do"
    static let examplesTitle = "Try asking"

    /// Read-only help from the context the person chooses.
    static let abilities: [(symbol: String, title: String, detail: String)] = [
        ("doc.text.magnifyingglass", "Summarize context", "What's here, what needs you, what's stuck."),
        ("arrow.up.forward.app", "Find your way around", "Opens sessions, searches, and opens Settings for you."),
        ("chart.bar.doc.horizontal", "Understand your sessions", "Answers from the session and task context you choose."),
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
    static let home = SkipPageSnapshot(key: "local-assistant", title: "Orchestrator", text: "")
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
    /// When the question being answered was asked, and how long the last
    /// answer took: shown as "Thinking 3s", then "Worked for 4s".
    var askedAt: Date?
    var workedFor: TimeInterval?
    /// The sessions Skip's `[S3]` citations name in this conversation, by
    /// handle; a session keeps its handle for the whole conversation.
    var references: [String: SkipEvidenceReference] = [:]
    var preservesInterruptedTurn = false
    var error: String?
    /// First summaries that failed in a row, and when the last one did:
    /// a failed first summary is tried again on a backoff.
    var failures = 0
    var failedAt: Date?
}

/// Local Claude/Codex assistant. Capability discovery fails closed for older
/// cores; conversations are kept only in this window and scoped to its owner.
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
    /// Home's local-provider composer.
    var draft = ""
    var scopes: [OrchestratorScope] = []
    private var capturedContext: [String: String] = [:]
    private var capturedSessionIDs: [String: Set<String>] = [:]
    @ObservationIgnored var readSessionRows: (String) -> [LocalSessionRow] = { _ in [] }
    @ObservationIgnored var firstAnswerTimeout: Duration = .seconds(45)
    private static let answerTimeout: Duration = .seconds(200)
    /// The page conversation's own composer (`SkipPanelView`): its typed
    /// questions, and one taken back when the connection drops. Never Home's
    /// direct-message draft, so a call's words never become a message.
    var pageDraft = ""
    /// Automatic summaries stay off on Home: only a submitted question
    /// starts a local provider turn.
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
    @ObservationIgnored private var stateReadRevision = 0
    @ObservationIgnored private var localTask: Task<Void, Never>?
    @ObservationIgnored private var pendingDraft: (text: String, scopes: [OrchestratorScope])?

    /// Runs one of Skip's app actions; false when it could not.
    @ObservationIgnored var perform: (SkipAppAction) -> Bool = { _ in false }
    /// A call with Skip about the page shown.
    let call: SkipCallModel
    let conversation: LocalConversationModel
    let dictation: LocalDictationModel

    init(client: CoreClient, defaults: UserDefaults = .standard, call: SkipCallServices? = nil,
         conversation: LocalConversationServices? = nil, dictation: LocalDictationServices? = nil) {
        self.client = client
        self.defaults = defaults
        self.call = SkipCallModel(services: call ?? .live(client))
        self.conversation = LocalConversationModel(services: conversation ?? .live(client))
        self.dictation = LocalDictationModel(services: dictation ?? .live)
        layout = defaults.string(forKey: Self.layoutKey).flatMap(SkipPanelLayout.init(rawValue:)) ?? .expanded
        self.call.ask = { [weak self] text, partial in
            guard let self else { throw CancellationError() }
            return try await self.askSpoken(text, partial: partial)
        }
        self.call.history = { [weak self] in self?.earlierTurns() ?? [] }
    }

    var isAvailable: Bool { state?.localAssistantAvailable ?? false }
    var isEnabled: Bool { isAvailable && state?.enabled == true }
    var providerName: String { state?.provider == "claude" ? "Claude" : "Codex" }
    var canSendLocal: Bool {
        isEnabled && page != nil && !isAsking && localTask == nil && !conversation.isOnCall && !dictation.isOn
            && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
    var thread: SkipPageThread? { page.flatMap { threads[$0.key] } }
    var isAsking: Bool { thread?.asking ?? false }
    /// Rendering can precede the new owner's run task by a frame. Never show
    /// the retired owner's transient audio text or errors during that gap.
    func speechFeedbackIsCurrent(owner: String) -> Bool { isEnabled && owner == identity }
    var canStartLocalConversation: Bool {
        isEnabled && !isAsking && !dictation.isOn && conversation.canStart
    }
    var localConversationHelp: String {
        if !conversation.isOnCall && isAsking {
            return "Wait for the current answer before starting a conversation."
        }
        return conversation.unavailable ?? "Talk using on-device speech and your local Claude or Codex. Interrupt stops an answer; End stops the microphone."
    }
    var canAsk: Bool {
        isEnabled && page != nil && !isAsking && !pageDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Reads whether the panel is on for `identity`, and keeps reading it.
    func run(identity: String) async {
        if identity != self.identity {
            conversation.end()
            dictation.cancel()
            // A call never carries on as someone else.
            if !self.identity.isEmpty, call.isOnCall {
                Task { await call.end(because: SkipVoiceCopy.identityChanged) }
            }
            localTask?.cancel()
            localTask = nil
            pendingDraft = nil
            generation += 1
            state = nil
            isSettingPending = false
            self.identity = identity
            threads = [:]
            draft = ""
            scopes = []
            capturedContext = [:]
            capturedSessionIDs = [:]
            pageDraft = ""
            error = nil
            // The page shown is read again for whoever is signed in now.
            scheduleSummary()
        }
        while !Task.isCancelled {
            await refreshState()
            try? await Task.sleep(for: .seconds(30))
        }
    }

    func refreshState() async {
        guard !isSettingPending else { return }
        let owner = identity
        let requestGeneration = generation
        stateReadRevision += 1
        let revision = stateReadRevision
        do {
            let loaded = try await client.skipPanelState()
            guard owner == identity, requestGeneration == generation, revision == stateReadRevision else { return }
            await applyLocalState(loaded)
        } catch {
            guard owner == identity, requestGeneration == generation, revision == stateReadRevision else { return }
            // A status read can time out while the independent answer socket is healthy.
            // Identity, connection loss and explicit unavailable states invalidate it.
        }
    }

    /// A provider change retires its owned question even when both providers
    /// remain usable. Capability reads follow state changes without waiting
    /// for Home's periodic refresh and never request audio permission.
    private func applyLocalState(_ loaded: SkipPanelState) async {
        let previous = state
        let wasEnabled = isEnabled
        let providerChanged = previous.map { $0.backend != loaded.backend || $0.provider != loaded.provider } ?? false
        state = loaded
        if providerChanged || (wasEnabled && !isEnabled) {
            invalidateLocalRequest()
        }
        if !wasEnabled && isEnabled { scheduleSummary() }
        if previous != loaded { await conversation.refreshAvailability(localReady: isEnabled) }
    }

    /// The core connection changed. Conversations and the drafts are kept;
    /// whatever was being asked is let go: a question goes back into the
    /// page's own composer (never Home's direct-message draft), and the
    /// page's summary is asked again where pages are summarized.
    func connectionChanged() {
        // Capture a page question before invalidation removes its pending
        // turn. Home restores its own draft and scopes through pendingDraft.
        if pendingDraft == nil, page?.key != "local-assistant", thread?.asking == true,
           let question = thread?.turns.last, question.role == "user", pageDraft.isEmpty {
            pageDraft = question.content
        }
        state = nil
        invalidateLocalRequest()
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

    /// Asks for the page's summary once it has rested, when the panel is
    /// open and Skip has not summarized this page, or summarized it a while
    /// ago and it has changed since.
    private func scheduleSummary() {
        summaryTask?.cancel()
        guard summarizesPages, isEnabled, layout != .collapsed, let page else { return }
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
            let answer = try await client.localAssistantAnswer(SkipAskParams(page: SkipPage(text: page.text, title: page.title)))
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
        guard isEnabled, page != nil, !text.isEmpty, !isAsking else { return }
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
    private struct HomeContext {
        let scopes: [OrchestratorScope]
        let text: String?
        let hidden: Set<String>
        let taskTopics: [WorkGroupTopic]?
    }

    private func send(
        _ text: String, spoken: Bool = false, preserveInterrupted: Bool = false,
        home: HomeContext? = nil, partial: (@MainActor (String) -> Void)? = nil
    ) async throws -> SkipAnswer {
        guard isEnabled, let page else { throw SkipCallError(SkipPanelCopy.noPage) }
        let identity = self.identity
        let generation = self.generation
        var thread = threads[page.key] ?? SkipPageThread(text: page.text)
        let earlier = earlierTurns()
        thread.turns.append(SkipTurn(content: text, role: "user"))
        thread.suggestions = []
        thread.asking = true
        thread.askedAt = Date()
        thread.workedFor = nil
        thread.preservesInterruptedTurn = preserveInterrupted
        thread.error = nil
        threads[page.key] = thread
        var evidence: SkipEvidence?
        do {
            var context = page.text
            if let home {
                if page.key == "local-assistant" {
                    evidence = await self.evidence(home)
                    try Task.checkCancellation()
                    guard generation == self.generation, identity == self.identity else { throw CancellationError() }
                    let fallback = "Session index and workspace history could not be read. Use the available context and explain the gap when it affects the answer."
                    context = [home.text, evidence?.text ?? fallback,
                               evidence == nil && home.text == nil ? page.text : nil]
                        .compactMap { $0 }.joined(separator: "\n\n")
                    remember(evidence, on: page.key)
                } else {
                    context = home.text ?? page.text
                }
            }
            let params = SkipAskParams(
                page: SkipPage(text: context, title: page.title), question: OrchestratorDraft.parse(text).text, spoken: spoken, turns: earlier
            )
            let answer = try await answer(params, partial: partial)
            // A call hung up while Skip answered: nothing is added or run.
            try Task.checkCancellation()
            guard generation == self.generation else { throw SkipCallError(SkipVoiceCopy.lost) }
            guard identity == self.identity else { throw SkipCallError(SkipVoiceCopy.identityChanged) }
            threads[page.key]?.turns.append(SkipTurn(content: answer.message, role: "assistant"))
            let worked = threads[page.key]?.askedAt.map { Date().timeIntervalSince($0) }
            threads[page.key]?.workedFor = worked
            threads[page.key]?.suggestions = answer.suggestions
            threads[page.key]?.actions = []
            threads[page.key]?.asking = false
            threads[page.key]?.preservesInterruptedTurn = false
            // The person asked: Skip's actions run now, in order, and each
            // is noted on the page it was asked from.
            for action in answer.actions { run(action, from: page.key) }
            return answer
        } catch {
            // The local assistant failed or wrote nothing in time: the
            // session index's own list answers instead, said as such.
            if let evidence, !spoken, !(error is CancellationError),
               !Task.isCancelled, identity == self.identity, generation == self.generation {
                let reason = (error as? SkipSlowAnswer)?.errorDescription.map { "\(providerName) \($0)" }
                    ?? "\(providerName) couldn't answer (\(error.localizedDescription))"
                let fallback = SkipAnswer(actions: [], message: "\(reason), so here is what the session evidence shows.\n\n\(evidence.fallback)", suggestions: [])
                threads[page.key]?.turns.append(SkipTurn(content: fallback.message, role: "assistant"))
                let worked = threads[page.key]?.askedAt.map { Date().timeIntervalSince($0) }
                threads[page.key]?.workedFor = worked
                threads[page.key]?.asking = false
                threads[page.key]?.preservesInterruptedTurn = false
                return fallback
            }
            // A changed connection already took the question back.
            if identity == self.identity, generation == self.generation {
                if !preserveInterrupted { threads[page.key]?.turns.removeLast() }
                threads[page.key]?.asking = false
                threads[page.key]?.preservesInterruptedTurn = false
                if let timeout = error as? SkipSlowAnswer {
                    threads[page.key]?.error = "\(providerName) \(timeout.errorDescription ?? "took too long."). Try again."
                } else if !(error is CancellationError) { threads[page.key]?.error = error.localizedDescription }
                else if preserveInterrupted { threads[page.key]?.error = "Spoken turn interrupted before an answer." }
            }
            throw error
        }
    }

    /// Answers one question about `context` where it was asked, such as a
    /// session: the page stays put, nothing joins the Orchestrator's
    /// conversation and no action runs until the person picks it.
    /// `partial` is told the answer so far.
    func answerInline(_ question: String, title: String, context: String,
                      partial: @escaping @MainActor (String) -> Void = { _ in }) async throws -> SkipAnswer {
        guard isEnabled else { throw SkipCallError(SkipPanelCopy.inlineOff) }
        let identity = self.identity
        let generation = self.generation
        let params = SkipAskParams(page: SkipPage(text: context, title: title), question: OrchestratorDraft.parse(question).text)
        let answer = try await client.localAssistantAnswer(params) { text in await partial(text) }
        try Task.checkCancellation()
        guard generation == self.generation, identity == self.identity else {
            throw SkipCallError(SkipPanelCopy.inlineChanged)
        }
        return answer
    }

    /// Carries an answer given in place into the Orchestrator's own
    /// conversation, question first, so it can be followed up there.
    func carryInline(_ question: String, scope: OrchestratorScope, answer: String, owner: String) {
        guard isEnabled, owner == identity else { return }
        let key = "local-assistant"
        var thread = threads[key] ?? SkipPageThread(text: "")
        thread.turns.append(SkipTurn(content: OrchestratorDraft.message(question, scopes: [scope]), role: "user"))
        thread.turns.append(SkipTurn(content: answer, role: "assistant"))
        thread.suggestions = []
        thread.error = nil
        threads[key] = thread
    }

    /// Bound both startup and completion, even when the bridge keeps
    /// returning empty reads or a provider stops after sending partial text.
    private func answer(
        _ params: SkipAskParams, partial: (@MainActor (String) -> Void)?
    ) async throws -> SkipAnswer {
        let watch = SkipAnswerWatch()
        let client = self.client
        let request = Task { @MainActor in
            try await client.localAssistantAnswer(params) { text in
                if !text.isEmpty { await MainActor.run { watch.wrote = true } }
                await partial?(text)
            }
        }
        let watchdog = Task { @MainActor in
            do {
                try await Task.sleep(for: firstAnswerTimeout)
                if watch.wrote { try await Task.sleep(for: Self.answerTimeout - firstAnswerTimeout) }
                watch.timeout = SkipSlowAnswer(wrote: watch.wrote)
                request.cancel()
            } catch is CancellationError {}
        }
        defer { watchdog.cancel() }
        do {
            return try await withTaskCancellationHandler { try await request.value } onCancel: { request.cancel() }
        } catch {
            if let timeout = watch.timeout, !Task.isCancelled { throw timeout }
            throw error
        }
    }

    private func evidence(_ home: HomeContext) async -> SkipEvidence? {
        guard client.offers(CoreMethod.skipPanelEvidence) else { return nil }
        let params = SkipEvidenceRequest.params(
            scopes: home.scopes, captured: capturedSessionIDs, hidden: home.hidden,
            rows: Array(visibleSessions(owner: identity).filter { !home.hidden.contains($0.id) }.prefix(2_000)),
            topics: home.taskTopics, references: thread?.references ?? [:]
        )
        return try? await client.skipPanelEvidence(params)
    }

    private func remember(_ evidence: SkipEvidence?, on key: String) {
        guard let evidence else { return }
        for reference in evidence.references { threads[key, default: SkipPageThread(text: "")].references[reference.handle] = reference }
    }

    /// Runs one of Skip's actions, from a button or an answer.
    func run(_ action: SkipAppAction, from key: String? = nil) {
        let key = key ?? page?.key
        let ran = perform(action)
        guard let key else { return }
        threads[key]?.done.append(ran ? SkipPanelCopy.done(action) : SkipPanelCopy.notFound)
        if ran { threads[key]?.actions.removeAll { $0 == action } }
    }

    func handleSessionNavigation(in model: AppModel) -> Bool {
        guard canSendLocal, identity == model.readIdentity, let page,
              scopes.isEmpty || (scopes.count == 1 && scopes.first?.kind == "Sessions"),
              let target = OrchestratorEvidence.openTarget(draft) else { return false }
        let allowed = scopes.first.map { capturedSessionIDs[$0.id, default: []] }
        let visible = model.sessionSearchSource.rows(model: model, relay: model.relay).values.filter {
            !model.hiddenSessionIDs.contains($0.id) && (allowed?.contains($0.id) ?? true)
        }
        let matches = OrchestratorEvidence.matchingSessions(target, visible: Array(visible), roster: model.relay.roster)
        guard matches.count == 1, let row = matches.first else {
            threads[page.key, default: SkipPageThread(text: page.text)].error = matches.isEmpty
                ? "No matching session here. Check the name or session ID."
                : "More than one session matches. Use the full session ID."
            return true
        }
        threads[page.key]?.error = nil
        draft = ""
        scopes = []
        model.page = .sessions
        model.selectedLocalSession = row
        return true
    }

    /// Runs the selected local provider. No Relay messages or hosted fallback.
    func sendLocal(taskTopics: [WorkGroupTopic]? = nil, taskOwner: String? = nil, hidden: Set<String> = []) async {
        guard canSendLocal else { return }
        guard taskOwner == nil || taskOwner == identity else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let (context, requestContext) = preparedLocalContext(taskTopics: taskTopics, hidden: hidden)
        let owner = identity
        let requestGeneration = generation
        pendingDraft = (text, context)
        draft = ""
        scopes = []
        let home = HomeContext(scopes: context, text: requestContext, hidden: hidden, taskTopics: taskTopics)
        let task = Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await self.send(OrchestratorDraft.message(text, scopes: context), home: home)
                guard self.identity == owner, self.generation == requestGeneration else { return }
                self.pendingDraft = nil
            } catch {
                guard self.identity == owner, self.generation == requestGeneration else { return }
                self.restorePendingDraft()
                if !Task.isCancelled { Task { await self.refreshState() } }
            }
        }
        localTask = task
        await task.value
        if identity == owner, generation == requestGeneration { localTask = nil }
    }

    private func preparedLocalContext(taskTopics: [WorkGroupTopic]?, hidden: Set<String> = []) -> ([OrchestratorScope], String?) {
        if page?.key == "local-assistant" { show(visiblePage(owner: identity, hidden: hidden)) }
        let visible = visibleSessions(owner: identity).filter { !hidden.contains($0.id) }
        let context = scopes.filter { SkipEvidenceRequest.applies($0, captured: capturedSessionIDs, hidden: hidden) }.map { scope -> OrchestratorScope in
            if scope.kind == "Time" {
                capturedContext[scope.id] = OrchestratorEvidence.metadata(visible, period: scope.title)
                return scope
            }
            guard scope.kind == "Task", scope.reference.hasPrefix("work-group:") else { return scope }
            let id = String(scope.reference.dropFirst("work-group:".count))
            if let group = taskTopics?.first(where: { $0.id == id }),
               let (current, detail) = OrchestratorEvidence.task(group, visible: visible) {
                capturedContext[scope.id] = detail
                return current
            }
            capturedContext[scope.id] = "No current owner-qualified task evidence is available. Reference only; the task may have expired or become unavailable."
            return OrchestratorScope(kind: "Task", title: "Unavailable task", reference: scope.reference)
        }
        let requestContext = context.isEmpty ? nil : context.map {
            "\($0.kind): \($0.title)\nReference: \($0.reference)\n\(capturedContext[$0.id] ?? "Only the reference is available; no transcript has been read.")"
        }.joined(separator: "\n\n")
        return (context, requestContext)
    }

    func startLocalConversation(owner: String, current: @escaping () -> Bool,
                                taskTopics: @escaping () -> [WorkGroupTopic]?,
                                hidden: @escaping () -> Set<String> = { [] }) async {
        guard isEnabled, owner == identity, !dictation.isOn, !isAsking else { return }
        let token = contextSelectionToken
        conversation.isCurrent = { [weak self] in
            guard let self else { return false }
            return current() && self.isEnabled && token == self.contextSelectionToken
        }
        conversation.ask = { [weak self] text, partial in
            guard let self, current(), token == self.contextSelectionToken, self.isEnabled, !self.isAsking else { throw CancellationError() }
            let hidden = hidden()
            let topics = taskTopics()
            let (scopes, context) = self.preparedLocalContext(taskTopics: topics, hidden: hidden)
            let home = HomeContext(scopes: scopes, text: context, hidden: hidden, taskTopics: topics)
            do {
                return try await self.send(OrchestratorDraft.message(text, scopes: scopes),
                                           spoken: true, preserveInterrupted: true, home: home, partial: partial).message
            } catch {
                if !Task.isCancelled { await self.refreshState() }
                throw error
            }
        }
        await conversation.start()
    }

    func startLocalDictation(owner: String, current: @escaping () -> Bool) async {
        guard isEnabled, owner == identity, !conversation.isOnCall else { return }
        let token = contextSelectionToken
        await dictation.start(current: { [weak self] in
            guard let self else { return false }
            return current() && self.isEnabled && token == self.contextSelectionToken
        }, append: { [weak self] text in
            guard let self, current(), token == self.contextSelectionToken else { return }
            self.draft += self.draft.isEmpty || self.draft.last?.isWhitespace == true ? text : " " + text
        })
    }

    /// A picker choice belongs to the owner and connection that displayed it.
    struct ContextSelectionToken: Equatable, Hashable {
        fileprivate let owner: String
        fileprivate let generation: Int
    }

    var contextSelectionToken: ContextSelectionToken {
        ContextSelectionToken(owner: identity, generation: generation)
    }

    func visibleSessions(owner: String) -> [LocalSessionRow] {
        guard isEnabled, owner == identity else { return [] }
        return readSessionRows(owner).sorted {
            if $0.updatedAt != $1.updatedAt { return ($0.updatedAt ?? .distantPast) > ($1.updatedAt ?? .distantPast) }
            return $0.id < $1.id
        }
    }

    func visiblePage(owner: String, hidden: Set<String> = []) -> SkipPageSnapshot {
        // The current rows are loaded independently of the Sessions view.
        // They are supplementary context when the full evidence cannot be read.
        let rows = visibleSessions(owner: owner).filter { !hidden.contains($0.id) }
        let text = OrchestratorEvidence.metadata(Array(rows.prefix(SkipPageDescriber.sessionRows)))
        return SkipPageSnapshot(key: SkipPageSnapshot.home.key, title: SkipPageSnapshot.home.title, text: text)
    }

    @discardableResult
    func captureContext(reference: String, text: String, token: ContextSelectionToken? = nil, owner: String? = nil, sessionIDs: Set<String>? = nil) -> Bool {
        guard isEnabled, token == nil || token == contextSelectionToken,
              owner == nil || owner == identity else { return false }
        capturedContext[reference] = String(text.prefix(10_000))
        capturedSessionIDs[reference] = sessionIDs ?? Set(visibleSessions(owner: identity).map(\.id))
        return true
    }

    private func restorePendingDraft() {
        guard let pending = pendingDraft else { return }
        pendingDraft = nil
        draft = SkipDirect.restored(pending.text, into: draft)
        for scope in pending.scopes where !scopes.contains(where: { $0.id == scope.id }) { scopes.append(scope) }
    }

    private func invalidateLocalRequest() {
        conversation.end()
        dictation.cancel()
        generation += 1
        summaryTask?.cancel()
        retryTask?.cancel()
        localTask?.cancel()
        localTask = nil
        isSettingPending = false
        for key in threads.keys where threads[key]?.asking == true {
            threads[key]?.asking = false
            if threads[key]?.preservesInterruptedTurn == true {
                threads[key]?.error = "Spoken turn interrupted because the local connection changed."
            } else if threads[key]?.turns.last?.role == "user" { threads[key]?.turns.removeLast() }
            threads[key]?.preservesInterruptedTurn = false
        }
        restorePendingDraft()
    }

    func setEnabled(_ enabled: Bool) async {
        guard isAvailable, !isSettingPending else { return }
        let owner = identity
        let requestGeneration = generation
        stateReadRevision += 1
        let revision = stateReadRevision
        let current = { owner == self.identity && requestGeneration == self.generation && revision == self.stateReadRevision }
        isSettingPending = true
        defer { if current() { isSettingPending = false } }
        error = nil
        do {
            let loaded = try await client.skipPanelSetEnabled(SkipEnabledParams(enabled: enabled))
            guard current() else { return }
            isSettingPending = false
            await applyLocalState(loaded)
        } catch {
            if current() { self.error = error.localizedDescription }
        }
    }
}

/// Whether a local answer has written anything yet.
@MainActor
private final class SkipAnswerWatch {
    var wrote = false
    var timeout: SkipSlowAnswer?
}

private struct SkipSlowAnswer: LocalizedError {
    let wrote: Bool
    var errorDescription: String? { wrote ? "took too long to finish answering" : "took too long to start answering" }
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
