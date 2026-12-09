import RelayDesktopCore
import SwiftUI

/// The same context picker is used by + and by typing @. References remain
/// readable and editable in the draft, including the qualified session id.
struct OrchestratorContextButton: View {
    @Environment(AppModel.self) private var model
    @Binding var draft: String
    @Binding var scopes: [OrchestratorScope]
    @State private var showing = false
    @State private var category: Kind?
    @State private var search = ""

    enum Kind: String, CaseIterable {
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
    }
    struct Choice: Identifiable {
        let id: String
        let title: String
        let detail: String
        let reference: String
        var sessionIDs: Set<String> = []
    }

    var body: some View {
        Button { category = nil; search = ""; showing.toggle() } label: {
            Image(systemName: "plus").zoomFont(size: 18).zoomFrame(width: 30, height: 30)
        }
        .buttonStyle(NavButtonStyle(kind: .icon))
        .accessibilityLabel("Add context")
        .popover(isPresented: $showing, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 10) {
                if let category {
                    Button { self.category = nil; search = "" } label: {
                        Label(category.rawValue, systemImage: "chevron.left")
                    }.buttonStyle(CloudControlStyle(flat: true))
                    TextField("Search \(category.rawValue.lowercased())", text: $search)
                        .textFieldStyle(.roundedBorder)
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 4) {
                            let choices = choices(category).filter {
                                search.isEmpty || ($0.title + " " + $0.detail).localizedCaseInsensitiveContains(search)
                            }
                            let owner = model.readIdentity
                            let token = model.skipPanel.contextSelectionToken
                            if choices.isEmpty {
                                Text("No \(category.rawValue.lowercased()) context available.")
                                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary).zoomPadding(8)
                            }
                            ForEach(choices) { choice in
                                Button { insert(choice, kind: category, owner: owner, token: token) } label: {
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(choice.title).zoomFont(size: 13).lineLimit(2)
                                        if !choice.detail.isEmpty {
                                            Text(choice.detail).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary).lineLimit(2)
                                        }
                                    }.frame(maxWidth: .infinity, alignment: .leading)
                                }.buttonStyle(CloudControlStyle(flat: true, height: 48))
                            }
                        }
                    }.zoomFrame(maxHeight: 300)
                } else {
                    Text("Ask about").zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                    ForEach(Kind.allCases, id: \.self) { kind in
                        Button { category = kind } label: {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(kind.rawValue).zoomFont(size: 13)
                                Text(kind.detail).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                            }.frame(maxWidth: .infinity, alignment: .leading)
                        }.buttonStyle(CloudControlStyle(flat: true, height: 48))
                    }
                }
            }.zoomPadding(14).zoomFrame(width: 320)
        }
        .onChange(of: draft) { _, text in
            if text == "@" || text.hasSuffix(" @") || text.hasSuffix("\n@") {
                category = nil; search = ""; showing = true
            }
        }
        .onChange(of: model.readIdentity) { showing = false; category = nil; search = "" }
        .task(id: showing) {
            if showing { await model.refreshWorkGroups(); await model.relay.refresh(.roster) }
        }
    }

    private func insert(_ choice: Choice, kind: Kind, owner: String, token: SkipPanelModel.ContextSelectionToken) {
        guard model.isCoreConnected, owner == model.readIdentity,
              model.skipPanel.captureContext(reference: choice.reference, text: choice.detail, token: token, sessionIDs: choice.sessionIDs) else {
            showing = false
            return
        }
        if draft.hasSuffix("@") { draft.removeLast() }
        if !scopes.contains(where: { $0.id == choice.reference }) {
            scopes.append(OrchestratorScope(kind: kind.rawValue, title: choice.title, reference: choice.reference))
        }
        showing = false
    }

    private func choices(_ kind: Kind) -> [Choice] {
        let visible = model.skipPanel.visibleSessions(owner: model.readIdentity).filter { !model.hiddenSessionIDs.contains($0.id) }
        let dependencies = Set(visible.map(\.id))
        switch kind {
        case .task:
            return (model.workGroupTopics ?? []).compactMap { topic in
                guard let (scope, detail) = OrchestratorEvidence.task(topic, visible: visible) else { return nil }
                return Choice(id: topic.id, title: scope.title, detail: detail, reference: scope.reference, sessionIDs: dependencies)
            }
        case .person, .agent:
            return model.relay.roster.filter { $0.kind == (kind == .person ? "human" : "agent") }
                .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
                .map { agent in Choice(id: agent.address ?? agent.name, title: agent.name,
                    detail: agent.description + "\n" + OrchestratorEvidence.metadata(OrchestratorEvidence.rosterRows(agent, roster: model.relay.roster, visible: visible)),
                    reference: "[\(kind.rawValue): @\(agent.address ?? agent.name)]", sessionIDs: dependencies) }
        case .session:
            return visible.map {
                Choice(id: $0.id, title: $0.title, detail: SkipPageDescriber.session($0, entries: model.skipPanel.transcript?.id == $0.id ? model.skipPanel.transcript?.entries ?? [] : []).text,
                       reference: "[Session: \($0.title); source: \($0.source); id: \($0.sessionID)]", sessionIDs: [$0.id])
            }
        case .time:
            return ["Today", "This week", "This month"].map { Choice(id: $0, title: $0, detail: OrchestratorEvidence.metadata(visible, period: $0), reference: "[Time: \($0)]", sessionIDs: dependencies) }
        }
    }
}

/// Contextual entry from a session or the sessions table. It opens the same
/// owner-bound Skip conversation, with the chosen scope visible in the draft.
struct AskOrchestratorBar: View {
    let scope: String
    var rows: [LocalSessionRow]? = nil
    var sessionRow: LocalSessionRow? = nil
    var transcriptEntries: [LocalTranscriptEntry] = []
    @Environment(AppModel.self) private var model
    @State private var question = ""
    @State private var contextOwner = ""
    @State private var contextToken: SkipPanelModel.ContextSelectionToken?
    @FocusState private var questionFocused: Bool

    var body: some View {
        if model.skipPanel.isEnabled {
            HStack(spacing: 8) {
                BrandMarkView(width: 16).accessibilityHidden(true)
                TextField("Ask Skip about \(scope)…", text: $question)
                    .textFieldStyle(.plain).focused($questionFocused).onSubmit(ask)
                if !questionFocused {
                    Button("/") { questionFocused = true }
                        .keyboardShortcut("/", modifiers: [])
                        .buttonStyle(.plain).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        .zoomPadding(.horizontal, 5).zoomPadding(.vertical, 1)
                        .overlay(RoundedRectangle(cornerRadius: 4).stroke(CloudTheme.border))
                        .accessibilityLabel("Focus Ask Skip")
                }
                Button(action: ask) { Image(systemName: "arrow.up") }
                    .buttonStyle(CloudControlStyle(flat: true, height: 26, horizontalPadding: 0))
                    .zoomFrame(width: 26, height: 26).disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Ask Skip")
            }
            .zoomFont(size: 14).zoomPadding(.leading, 10).zoomPadding(.trailing, 5).zoomFrame(height: 36)
            .background(CloudTheme.background, in: RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(questionFocused ? CloudTheme.ring.opacity(0.55) : CloudTheme.border))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.ring.opacity(0.16), lineWidth: questionFocused ? 4 : 0).padding(-2))
            .zoomFrame(maxWidth: sessionRow == nil ? .infinity : 760)
            .zoomPadding(.horizontal, sessionRow == nil ? 18 : 32)
            .zoomPadding(.top, sessionRow == nil ? 16 : 40)
            .zoomPadding(.bottom, sessionRow == nil ? 0 : 24)
            .frame(maxWidth: .infinity)
            .onChange(of: model.readIdentity, initial: true) { resetContext() }
            .onChange(of: model.skipPanel.contextSelectionToken, initial: true) { resetContext() }
            .onChange(of: sessionRow?.id) { resetContext() }
        }
    }
    private func ask() {
        guard model.skipPanel.isEnabled, let contextToken,
              contextOwner == model.readIdentity, contextToken == model.skipPanel.contextSelectionToken,
              !question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let scope: OrchestratorScope
        let text: String
        let sessionIDs: Set<String>
        if let row = sessionRow {
            guard !model.hiddenSessionIDs.contains(row.id) else { return }
            let evidence = OrchestratorEvidence.reader(row, entries: transcriptEntries)
            scope = evidence.0
            text = evidence.1
            sessionIDs = [row.id]
        } else {
            let context = "[Sessions filter: \(model.sessionSearch.isEmpty ? "All sessions" : model.sessionSearch)]"
            scope = OrchestratorScope(kind: "Sessions", title: model.sessionSearch.isEmpty ? "All sessions" : model.sessionSearch, reference: context)
            let visible = (rows ?? model.skipPanel.visibleSessions(owner: model.readIdentity)).filter { !model.hiddenSessionIDs.contains($0.id) }
            text = OrchestratorEvidence.metadata(visible)
            sessionIDs = Set(visible.map(\.id))
        }
        guard model.skipPanel.captureContext(reference: scope.reference, text: text, token: contextToken, owner: contextOwner, sessionIDs: sessionIDs) else { return }
        if !model.skipPanel.scopes.contains(where: { $0.id == scope.id }) { model.skipPanel.scopes.append(scope) }
        model.skipPanel.draft = SkipDirect.restored(question, into: model.skipPanel.draft)
        question = ""
        model.showHome()
    }

    private func resetContext() {
        question = ""
        contextOwner = model.readIdentity
        contextToken = model.skipPanel.contextSelectionToken
    }
}
