import AppKit
import RelayDesktopCore
import SwiftUI

/// Opens the person's sessions from their other computers.
struct ElsewhereSessionsButton: View {
    @Environment(AppModel.self) private var model
    @State private var showing = false

    var body: some View {
        if model.client.offers(CoreMethod.sessionsElsewhere) {
            Button { showing = true } label: {
                Image(systemName: "laptopcomputer.and.arrow.down")
                    .zoomFont(size: 15)
                    .zoomFrame(width: 32, height: 32).contentShape(Rectangle())
            }
            .buttonStyle(HoverPlainButtonStyle(shape: RoundedRectangle(cornerRadius: 5)))
            .foregroundStyle(CloudTheme.secondary)
            .help(SessionsElsewhere.title)
            .accessibilityLabel(SessionsElsewhere.title)
            .sheet(isPresented: $showing) {
                ElsewhereSessionsSheet(client: model.client) { showing = false }
            }
        }
    }
}

private struct ElsewhereSessionsSheet: View {
    let client: CoreClient
    let close: () -> Void
    @State private var sessions: [SessionElsewhere] = []
    @State private var nextCursor: String?
    @State private var loading = false
    @State private var error: String?
    /// The session being copied or opened.
    @State private var working: String?
    /// The sessions copied here already, so a second press cannot copy one again.
    @State private var copied: Set<String> = []
    @State private var notes: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(SessionsElsewhere.title).zoomFont(.headline)
            Text(SessionsElsewhere.explanation).fixedSize(horizontal: false, vertical: true)
            Text(SessionsElsewhere.filesNote).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(sessions, id: \.sessionId) { session in
                        row(session)
                        Divider().overlay(CloudTheme.border)
                    }
                    if loading {
                        ProgressView().controlSize(.small).zoomPadding(20)
                    } else if sessions.isEmpty, error == nil, nextCursor == nil {
                        Text(SessionsElsewhere.empty).foregroundStyle(CloudTheme.secondary).zoomPadding(30)
                    } else if nextCursor != nil {
                        Button("Show older sessions") { Task { await load() } }.zoomPadding(12)
                    }
                }
            }.zoomFrame(height: 340)
            if let error {
                Text(error).zoomFont(.caption).foregroundStyle(CloudTheme.warning).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                if error != nil, !loading { Button("Try again") { Task { await load() } } }
                Spacer()
                Button("Done", action: close).keyboardShortcut(.cancelAction)
            }
        }
        .zoomPadding(20)
        .zoomFrame(width: 560)
        .task { await load() }
    }

    private func row(_ session: SessionElsewhere) -> some View {
        HStack(spacing: 12) {
            AgentIconView(source: session.source, size: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(SessionsElsewhere.name(session)).lineLimit(1)
                Text(SessionsElsewhere.detail(session)).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).lineLimit(1)
                if let note = notes[session.sessionId] {
                    Text(note).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            if working == session.sessionId { ProgressView().controlSize(.small) }
            if !copied.contains(session.sessionId) {
                Button(SessionsElsewhere.action) { Task { await continueHere(session) } }
                    .disabled(working != nil)
                    .accessibilityLabel("\(SessionsElsewhere.action) \(SessionsElsewhere.name(session))")
            }
        }
        .zoomPadding(.vertical, 8)
    }

    private func load() async {
        guard !loading else { return }
        loading = true
        defer { loading = false }
        error = nil
        do {
            let page = try await client.sessionsElsewhere(SessionsElsewhereParams(cursor: nextCursor))
            let known = Set(sessions.map(\.sessionId))
            sessions += page.sessions.filter { !known.contains($0.sessionId) }
            nextCursor = page.nextCursor
        } catch is CancellationError {
        } catch { self.error = error.localizedDescription }
    }

    private func continueHere(_ session: SessionElsewhere) async {
        guard working == nil, let folder = chooseFolder() else { return }
        let id = session.sessionId
        working = id
        defer { working = nil }
        notes[id] = nil
        do {
            let copy = try await client.sessionsContinueHere(SessionContinueParams(
                directory: folder, sessionId: id, source: session.source))
            copied.insert(id)
            let plan = SessionsElsewhere.plan(copy)
            switch await SessionPlanExecutor.shared.execute(key: "\(session.source):\(copy.sessionId)", plan: plan, refresh: { plan }) {
            case .focused, .dispatched: notes[id] = SessionsElsewhere.outcome(copy)
            case .failed(let message): notes[id] = SessionsElsewhere.outcome(copy, failure: message)
            }
        } catch { notes[id] = error.localizedDescription }
    }

    private func chooseFolder() -> String? {
        let panel = NSOpenPanel()
        panel.message = SessionsElsewhere.folderPrompt
        panel.prompt = "Continue"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        return panel.runModal() == .OK ? panel.url?.path : nil
    }
}
