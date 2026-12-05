import AppKit
import SwiftUI
import RelayDesktopCore


struct LocalSessionCountPreference: PreferenceKey {
    static var defaultValue: Int? = nil
    static func reduce(value: inout Int?, nextValue: () -> Int?) { value = nextValue() ?? value }
}

/// Sessions: the agent chats beside the one open, scoped to this machine.
struct LocalSessionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.windowIsVisible) private var windowIsVisible
    var relay: RelayModel
    @State private var onScreen = false

    private func reportListVisibility() {
        model.sessionListVisibilityChanged(onScreen && windowIsVisible)
    }

    var body: some View {
        let _ = BodyEvaluations.record("LocalSessionsView")
        // Sessions reads like Topics: the agent chats beside the one open.
        HStack(spacing: 0) {
            AgentChatsPanel()
            Divider().hidden().overlay(CloudTheme.border)
            if let row = model.selectedLocalSession {
                LocalTranscriptView(row: row, client: model.client, relay: relay)
                    .id(row.id)
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "bubble.left.and.bubble.right").zoomFont(size: 28)
                    Text("Pick a chat to read it.").zoomFont(size: 13)
                }
                .foregroundStyle(CloudTheme.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .preference(key: LocalSessionCountPreference.self, value: model.sessionResults.rows.count)
        // The chat list is fed only while it shows: on screen and in a
        // visible window. An open transcript sits beside it, so it stays fed.
        .onAppear { onScreen = true; reportListVisibility() }
        .onDisappear { onScreen = false; reportListVisibility() }
        .onChange(of: windowIsVisible) { reportListVisibility() }
    }
}
