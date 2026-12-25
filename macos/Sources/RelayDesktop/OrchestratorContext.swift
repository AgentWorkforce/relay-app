import RelayDesktopCore
import SwiftUI

/// Whether the + menu is open, and on which kind. Home owns it, so the
/// + in the composer and the menu below it share it.
struct AskTrayState: Equatable {
    var open = false
    var kind: AskContextKind?
    var search = ""
}

/// What the + menu can narrow a question to. Each kind is backed by data
/// this computer already has; see `AskContextTray.choices`.
enum AskContextKind: String, CaseIterable {
    case task = "Task", person = "Person", agent = "Agent", session = "Session", time = "Time"

    var detail: String {
        switch self {
        case .task: "One task and its agents"
        case .person: "Only one person's agents"
        case .agent: "One agent's sessions"
        case .session: "One of the latest sessions"
        case .time: "Today, this week or this month"
        }
    }

    var icon: String { Self.icon(forScope: rawValue) }

    /// A chosen context's symbol, by its `OrchestratorScope.kind`.
    static func icon(forScope kind: String) -> String {
        switch kind {
        case "Task": "checklist.unchecked"
        case "Person": "person"
        case "Agent": "cpu"
        case "Session", "Sessions": "apple.terminal"
        case "Time": "calendar"
        case "Machines": "desktopcomputer"
        default: "tag"
        }
    }
}

/// The + and @ menu, as a card under the composer: "Ask about" and the
/// kinds, then one kind's options. A choice becomes a chip above the draft
/// and its evidence goes with the next question; references stay readable
/// and editable in the draft, including the qualified session id.
/// `gtk/src/ui/skip_panel/context.rs` draws the same.
struct AskContextTray: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @Binding var tray: AskTrayState
    @Binding var draft: String
    @Binding var scopes: [OrchestratorScope]

    struct Choice: Identifiable {
        let id: String
        let title: String
        /// Short words beside the name, as the menu shows them.
        let hint: String
        /// The evidence Skip is given with the question.
        let detail: String
        let reference: String
        var sessionIDs: Set<String> = []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let kind = tray.kind {
                options(kind)
            } else {
                Text(HomeCopy.askAbout).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.secondary)
                    .zoomPadding(.horizontal, 10).zoomPadding(.top, 6).zoomPadding(.bottom, 4)
                ForEach(AskContextKind.allCases, id: \.self) { kind in
                    Button { tray.kind = kind; tray.search = "" } label: {
                        HStack(spacing: zoom.scale(10)) {
                            Image(systemName: kind.icon).zoomFont(size: 14).zoomFrame(width: 16)
                                .foregroundStyle(CloudTheme.secondary).accessibilityHidden(true)
                            Text(kind.rawValue).zoomFont(size: 14).fixedSize()
                            Text(kind.detail).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                        }
                    }
                    .buttonStyle(AskRowStyle(minHeight: 36, horizontalPadding: 10, trailing: "chevron.right"))
                    .accessibilityLabel("\(kind.rawValue): \(kind.detail)")
                }
            }
        }
        .zoomPadding(6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(CloudTheme.border, lineWidth: 1))
        .shadow(color: .black.opacity(0.18), radius: zoom.scale(20), y: zoom.scale(16))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(HomeCopy.askAbout)
    }

    @ViewBuilder private func options(_ kind: AskContextKind) -> some View {
        let owner = model.readIdentity
        let token = model.skipPanel.contextSelectionToken
        let all = choices(kind)
        let query = tray.search.trimmingCharacters(in: .whitespacesAndNewlines)
        let shown = all.filter { query.isEmpty || ($0.title + " " + $0.hint).localizedCaseInsensitiveContains(query) }
        Button { tray.kind = nil; tray.search = "" } label: {
            HStack(spacing: zoom.scale(4)) {
                Image(systemName: "chevron.left").zoomFont(size: 11, weight: .medium)
                Text(kind.rawValue).zoomFont(size: 12, weight: .medium)
            }
            .foregroundStyle(CloudTheme.secondary)
            .zoomPadding(.leading, 4).zoomPadding(.trailing, 8).zoomPadding(.top, 6).zoomPadding(.bottom, 4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).actionCursor()
        .accessibilityLabel("Back to Ask about")
        if all.count > 8 {
            TextField("Search \(kind.rawValue.lowercased())", text: $tray.search)
                .textFieldStyle(.plain).zoomFont(size: 13)
                .zoomPadding(.horizontal, 10).zoomFrame(height: 30)
                .background(CloudTheme.muted, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .zoomPadding(.horizontal, 4).zoomPadding(.bottom, 4)
        }
        if shown.isEmpty {
            Text(all.isEmpty ? "No \(kind.rawValue.lowercased()) context available." : "Nothing called “\(query)”")
                .zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).zoomPadding(10)
        } else {
            // A short list sits in the card; a long one scrolls within it.
            if shown.count > 8 {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) { optionRows(shown, kind: kind, owner: owner, token: token) }
                }
                .scrollBounceBehavior(.basedOnSize)
                .zoomFrame(height: 300)
            } else {
                optionRows(shown, kind: kind, owner: owner, token: token)
            }
        }
    }

    @ViewBuilder private func optionRows(_ shown: [Choice], kind: AskContextKind, owner: String,
                                         token: SkipPanelModel.ContextSelectionToken) -> some View {
        ForEach(shown) { choice in
            let picked = scopes.contains { $0.id == choice.reference }
            Button { insert(choice, kind: kind, owner: owner, token: token) } label: {
                HStack(spacing: zoom.scale(10)) {
                    Text(verbatim: choice.title).zoomFont(size: 14).lineLimit(1).truncationMode(.tail)
                        .layoutPriority(1)
                    if !choice.hint.isEmpty {
                        Text(verbatim: choice.hint).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                    }
                }
            }
            .buttonStyle(AskRowStyle(minHeight: 36, horizontalPadding: 10,
                                     trailing: picked ? "checkmark" : nil, trailingColor: CloudTheme.ring))
            .accessibilityAddTraits(picked ? .isSelected : [])
        }
    }

    private func insert(_ choice: Choice, kind: AskContextKind, owner: String, token: SkipPanelModel.ContextSelectionToken) {
        guard model.isCoreConnected, owner == model.readIdentity,
              model.skipPanel.captureContext(reference: choice.reference, text: choice.detail, token: token, sessionIDs: choice.sessionIDs) else {
            tray = AskTrayState()
            return
        }
        if draft.hasSuffix("@") { draft.removeLast() }
        if !scopes.contains(where: { $0.id == choice.reference }) {
            scopes.append(OrchestratorScope(kind: kind.rawValue, title: choice.title, reference: choice.reference))
        }
        tray = AskTrayState()
    }

    private func choices(_ kind: AskContextKind) -> [Choice] {
        let visible = model.skipPanel.visibleSessions(owner: model.readIdentity).filter { !model.hiddenSessionIDs.contains($0.id) }
        switch kind {
        case .task:
            return (model.workGroupTopics ?? []).compactMap { topic in
                guard let (scope, detail) = OrchestratorEvidence.task(topic, visible: visible) else { return nil }
                return Choice(id: topic.id, title: scope.title, hint: "", detail: detail, reference: scope.reference, sessionIDs: [])
            }
        case .person, .agent:
            return model.relay.roster.filter { $0.kind == (kind == .person ? "human" : "agent") }
                .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
                .map { agent in
                    let rows = OrchestratorEvidence.rosterRows(agent, roster: model.relay.roster, visible: visible)
                    let shared = OrchestratorEvidence.rosterAgents(agent, roster: model.relay.roster)
                        .compactMap(\.sharedSessionKey).filter { !model.hiddenSessionIDs.contains($0) }
                    return Choice(id: agent.address ?? agent.name, title: agent.name,
                        hint: kind == .agent ? (agent.provider ?? "") : "",
                        detail: agent.description + "\n" + OrchestratorEvidence.metadata(rows),
                        reference: "[\(kind.rawValue): @\(agent.address ?? agent.name)]", sessionIDs: Set(rows.map(\.id) + shared))
                }
        case .session:
            return visible.prefix(SkipPageDescriber.sessionRows).map {
                Choice(id: $0.id, title: $0.title,
                       hint: [$0.source, $0.agentName.map { "@\($0)" }].compactMap { $0 }.joined(separator: " · "),
                       detail: SkipPageDescriber.session($0, entries: model.skipPanel.transcript?.id == $0.id ? model.skipPanel.transcript?.entries ?? [] : []).text,
                       reference: "[Session: \($0.title); source: \($0.source); id: \($0.sessionID)]", sessionIDs: [$0.id])
            }
        case .time:
            return ["Today", "This week", "This month"].map { Choice(id: $0, title: $0, hint: "", detail: OrchestratorEvidence.metadata(visible, period: $0), reference: "[Time: \($0)]", sessionIDs: []) }
        }
    }
}

/// Opens the menu when @ is typed at the start of a word, closes it on a
/// change of account, and reads tasks and the roster while it is open.
struct AskTrayDriver: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var tray: AskTrayState
    let draft: String

    func body(content: Content) -> some View {
        content
            .onChange(of: draft) { _, text in
                if text == "@" || text.hasSuffix(" @") || text.hasSuffix("\n@") {
                    tray = AskTrayState(open: true)
                }
            }
            .onChange(of: model.readIdentity) { tray = AskTrayState() }
            .onExitCommand { if tray.open { tray = AskTrayState() } }
            .task(id: tray.open) {
                if tray.open { await model.refreshWorkGroups(); await model.relay.refresh(.roster) }
            }
    }
}

/// Contextual entry from a session or the sessions table. The answer opens
/// in place, under the question, and the page stays put; only "Continue in
/// Orchestrator" goes to the Orchestrator, carrying the exchange with it.
struct AskOrchestratorBar: View {
    let scope: String
    var rows: [LocalSessionRow]? = nil
    var sessionRow: LocalSessionRow? = nil
    var transcriptEntries: [LocalTranscriptEntry] = []
    var focusOnAppear = false
    @Environment(AppModel.self) private var model
    @State private var question = ""
    @State private var contextOwner = ""
    @State private var contextToken: SkipPanelModel.ContextSelectionToken?
    @State private var answer: InlineAnswer?
    @State private var asking: Task<Void, Never>?
    @FocusState private var questionFocused: Bool

    /// One question and its answer, shown where it was asked.
    struct InlineAnswer: Equatable {
        let question: String
        let subtitle: String
        let scope: OrchestratorScope
        let owner: String
        var text = ""
        var actions: [SkipAppAction] = []
        var finished = false
        var error: String?
    }

    static let sessionSuggestions = ["Summarise this session", "What else is related to this?"]

    var body: some View {
        if model.skipPanel.isEnabled {
            VStack(alignment: .leading, spacing: 8) {
                field
                if let answer {
                    card(answer)
                } else if sessionRow != nil, questionFocused, question.isEmpty {
                    suggestions
                }
            }
            .zoomFrame(maxWidth: sessionRow == nil ? .infinity : 760)
            .zoomPadding(.horizontal, sessionRow == nil ? 18 : 32)
            .zoomPadding(.top, sessionRow == nil ? 16 : 40)
            .zoomPadding(.bottom, sessionRow == nil ? 0 : 24)
            .frame(maxWidth: .infinity)
            .onChange(of: model.readIdentity, initial: true) { resetContext() }
            .onChange(of: model.skipPanel.contextSelectionToken, initial: true) { resetContext() }
            .onChange(of: sessionRow?.id) { resetContext() }
            .onAppear { if focusOnAppear { questionFocused = true } }
            .onDisappear { asking?.cancel() }
        }
    }

    private var field: some View {
        HStack(spacing: 8) {
            BrandMarkView(width: 16).accessibilityHidden(true)
            TextField("Ask the Orchestrator about \(scope)…", text: $question)
                .textFieldStyle(.plain).focused($questionFocused).onSubmit { ask() }
            if !questionFocused {
                Button("/") { questionFocused = true }
                    .keyboardShortcut("/", modifiers: [])
                    .buttonStyle(.plain).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    .zoomPadding(.horizontal, 5).zoomPadding(.vertical, 1)
                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(CloudTheme.border))
                    .accessibilityLabel("Focus Ask the Orchestrator")
            }
            Button { ask() } label: { Image(systemName: "arrow.up") }
                .buttonStyle(CloudControlStyle(flat: true, height: 26, horizontalPadding: 0))
                .zoomFrame(width: 26, height: 26)
                .disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || answer?.finished == false)
                .accessibilityLabel("Ask the Orchestrator")
        }
        .zoomFont(size: 14).zoomPadding(.leading, 10).zoomPadding(.trailing, 5).zoomFrame(height: 36)
        .background(CloudTheme.background, in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(questionFocused ? CloudTheme.ring.opacity(0.55) : CloudTheme.border))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.ring.opacity(0.16), lineWidth: questionFocused ? 4 : 0).padding(-2))
    }

    private var suggestions: some View {
        HStack(spacing: 6) {
            ForEach(Self.sessionSuggestions, id: \.self) { text in
                Button(text) { ask(text) }
                    .buttonStyle(CloudControlStyle(height: 30, horizontalPadding: 10))
                    .zoomFont(size: 13)
            }
        }
    }

    private func card(_ answer: InlineAnswer) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(answer.question).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary).lineLimit(2)
                    Text(answer.subtitle).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder).lineLimit(1)
                }
                Spacer(minLength: 0)
                Button { dismiss() } label: { Image(systemName: "xmark").zoomFont(size: 11) }
                    .buttonStyle(CloudControlStyle(flat: true, height: 24, horizontalPadding: 0))
                    .zoomFrame(width: 24, height: 24)
                    .accessibilityLabel("Dismiss answer")
            }
            if let error = answer.error {
                Text(error).zoomFont(size: 13).foregroundStyle(CloudTheme.danger).fixedSize(horizontal: false, vertical: true)
            } else if answer.text.isEmpty {
                Text(sessionRow == nil ? "Looking at these sessions…" : "Looking at the session…")
                    .zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                    .accessibilityAddTraits(.updatesFrequently)
            } else {
                ChatMarkdownView(SkipReply.visibleText(answer.text), conversation: true)
                    .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            }
            if answer.finished, answer.error == nil {
                if !answer.actions.isEmpty {
                    HStack(spacing: 6) {
                        ForEach(Array(answer.actions.enumerated()), id: \.offset) { _, action in
                            Button(SkipPanelCopy.label(action)) { model.skipPanel.run(action) }
                                .buttonStyle(CloudControlStyle(height: 30, horizontalPadding: 10))
                                .zoomFont(size: 13)
                        }
                    }
                }
                Button { continueInOrchestrator(answer) } label: {
                    HStack(spacing: 4) { Text("Continue in Orchestrator"); Image(systemName: "arrow.right") }
                }
                .buttonStyle(.plain).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
            }
        }
        .zoomPadding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border))
    }

    private func ask(_ suggested: String? = nil) {
        let text = (suggested ?? question).trimmingCharacters(in: .whitespacesAndNewlines)
        guard model.skipPanel.isEnabled, let contextToken, answer?.finished != false,
              contextOwner == model.readIdentity, contextToken == model.skipPanel.contextSelectionToken,
              !text.isEmpty else { return }
        let scope: OrchestratorScope
        let context: String
        let sessionIDs: Set<String>
        let subtitle: String
        if let row = sessionRow {
            guard !model.hiddenSessionIDs.contains(row.id) else { return }
            (scope, context) = OrchestratorEvidence.reader(row, entries: transcriptEntries)
            sessionIDs = [row.id]
            subtitle = row.title
        } else {
            let filter = model.sessionSearch.isEmpty ? "All sessions" : model.sessionSearch
            scope = OrchestratorScope(kind: "Sessions", title: filter, reference: "[Sessions filter: \(filter)]")
            let visible = (rows ?? model.skipPanel.visibleSessions(owner: model.readIdentity)).filter { !model.hiddenSessionIDs.contains($0.id) }
            context = OrchestratorEvidence.metadata(visible)
            sessionIDs = Set(visible.map(\.id))
            subtitle = filter
        }
        // The context is recorded as for any Orchestrator question, so the
        // same owner and hidden-session rules hold if it is carried over.
        guard model.skipPanel.captureContext(reference: scope.reference, text: context, token: contextToken,
                                             owner: contextOwner, sessionIDs: sessionIDs) else { return }
        let owner = contextOwner
        question = ""
        asking?.cancel()
        answer = InlineAnswer(question: text, subtitle: subtitle, scope: scope, owner: owner)
        asking = Task { @MainActor in
            do {
                let reply = try await model.skipPanel.answerInline(text, title: subtitle, context: context) { partial in
                    guard answer?.owner == owner, answer?.question == text else { return }
                    answer?.text = partial
                }
                guard answer?.owner == owner, answer?.question == text else { return }
                answer?.text = reply.message
                answer?.actions = reply.actions
                answer?.finished = true
            } catch {
                guard !(error is CancellationError), answer?.owner == owner, answer?.question == text else { return }
                answer?.error = error.localizedDescription
                answer?.finished = true
            }
        }
    }

    private func continueInOrchestrator(_ answer: InlineAnswer) {
        guard answer.owner == model.readIdentity, answer.error == nil, answer.finished else { return }
        model.skipPanel.carryInline(answer.question, scope: answer.scope, answer: answer.text, owner: answer.owner)
        dismiss()
        model.showHome()
    }

    private func dismiss() {
        asking?.cancel()
        asking = nil
        answer = nil
    }

    private func resetContext() {
        dismiss()
        question = ""
        contextOwner = model.readIdentity
        contextToken = model.skipPanel.contextSelectionToken
    }
}
