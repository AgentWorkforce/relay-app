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
              model.skipPanel.captureContext(reference: choice.reference, text: choice.detail, token: token) else {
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
        switch kind {
        case .task:
            return (model.workGroupTopics ?? []).compactMap { topic in
                guard let (scope, detail) = OrchestratorEvidence.task(topic, visible: visible) else { return nil }
                return Choice(id: topic.id, title: scope.title, detail: detail, reference: scope.reference)
            }
        case .person, .agent:
            return model.relay.roster.filter { $0.kind == (kind == .person ? "human" : "agent") }
                .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
                .map { agent in Choice(id: agent.address ?? agent.name, title: agent.name,
                    detail: agent.description + "\n" + OrchestratorEvidence.metadata(OrchestratorEvidence.rosterRows(agent, roster: model.relay.roster, visible: visible)),
                    reference: "[\(kind.rawValue): @\(agent.address ?? agent.name)]") }
        case .session:
            return visible.map {
                Choice(id: $0.id, title: $0.title, detail: SkipPageDescriber.session($0, entries: model.skipPanel.transcript?.id == $0.id ? model.skipPanel.transcript?.entries ?? [] : []).text,
                       reference: "[Session: \($0.title); source: \($0.source); id: \($0.sessionID)]")
            }
        case .time:
            return ["Today", "This week", "This month"].map { Choice(id: $0, title: $0, detail: OrchestratorEvidence.metadata(visible, period: $0), reference: "[Time: \($0)]") }
        }
    }
}

/// Contextual entry from a session or the sessions table. It opens the same
/// owner-bound Skip conversation, with the chosen scope visible in the draft.
struct AskOrchestratorBar: View {
    let scope: String
    var rows: [LocalSessionRow]? = nil
    @Environment(AppModel.self) private var model
    @State private var question = ""

    var body: some View {
        if model.skipPanel.isEnabled {
            HStack(spacing: 8) {
                Image(systemName: "point.3.connected.trianglepath.dotted").foregroundStyle(CloudTheme.secondary)
                TextField("Ask Skip about \(scope)…", text: $question)
                    .textFieldStyle(.plain).onSubmit(ask)
                Button(action: ask) { Image(systemName: "arrow.up") }
                    .buttonStyle(CloudControlStyle(flat: true)).disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Ask Skip")
            }
            .zoomFont(size: 14).zoomPadding(.horizontal, 12).zoomFrame(height: 36)
            .background(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border))
            .zoomPadding(.horizontal, 18).zoomPadding(.vertical, 8)
            .onChange(of: model.readIdentity) { question = "" }
        }
    }
    private func ask() {
        guard model.skipPanel.isEnabled, !question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let context = model.selectedLocalSession.map { "[Session: \($0.title); source: \($0.source); id: \($0.sessionID)]" }
            ?? "[Sessions filter: \(model.sessionSearch.isEmpty ? "All sessions" : model.sessionSearch)]"
        let scope = OrchestratorScope(kind: model.selectedLocalSession == nil ? "Sessions" : "Session",
            title: model.selectedLocalSession?.title ?? (model.sessionSearch.isEmpty ? "All sessions" : model.sessionSearch), reference: context)
        if let row = model.selectedLocalSession {
            model.skipPanel.captureContext(reference: context, text: SkipPageDescriber.session(row,
                entries: model.skipPanel.transcript?.id == row.id ? model.skipPanel.transcript?.entries ?? [] : []).text)
        } else {
            let visible = (rows ?? model.skipPanel.visibleSessions(owner: model.readIdentity)).filter { !model.hiddenSessionIDs.contains($0.id) }
            model.skipPanel.captureContext(reference: context, text: OrchestratorEvidence.metadata(visible))
        }
        if !model.skipPanel.scopes.contains(where: { $0.id == scope.id }) { model.skipPanel.scopes.append(scope) }
        model.skipPanel.draft = SkipDirect.restored(question, into: model.skipPanel.draft)
        question = ""
        model.showHome()
    }
}
