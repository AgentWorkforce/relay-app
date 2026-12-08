import AppKit
import RelayDesktopCore
import SwiftUI

extension BetaFeatures {
    /// Whether this build shows beta features, from its bundle version
    /// (`AppInfo.version`). Read in views only.
    static var enabled: Bool { isBeta(version: AppInfo.version) }
}

extension BetaHome {
    /// Home on this build, from its bundle version (`AppInfo.version`).
    /// Read in views and `MainWindowView`'s wiring only.
    static var thisBuild: BetaHome { BetaFeatures.home(version: AppInfo.version) }
}

/// Home's conversation on a stable build: Skip summarizes Home and answers
/// questions about it (`SkipPanelModel.ask`), with dictation and no call
/// button. `gtk/src/ui/skip_panel/ask.rs` does the same. When Home's direct
/// messages with Skip graduate from beta, this file goes.
struct HomePageConversation: View {
    @Bindable var panel: SkipPanelModel
    @Environment(\.uiZoom) private var zoom
    @FocusState private var composerFocused: Bool

    var body: some View {
        let thread = panel.thread
        let turns = thread?.turns ?? []
        VStack(alignment: .leading, spacing: zoom.scale(16)) {
            if turns.isEmpty {
                HStack(spacing: zoom.scale(10)) {
                    SkipMark(size: zoom.scale(30))
                    Text(HomeCopy.heading).zoomFont(size: 24, weight: .semibold)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, zoom.scale(24))
            }
            if let summary = thread?.summary, panel.isEnabled {
                ChatMarkdownView(SkipReply.visibleText(summary), conversation: true)
                    .textSelection(.enabled)
                    .padding(zoom.scale(14))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.card))
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: 1))
            }
            ForEach(Array(turns.enumerated()), id: \.offset) { _, turn in
                SkipTurnRow(turn: turn)
            }
            if thread?.asking == true {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text(SkipPanelCopy.thinking).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
            }
            if let error = thread?.error {
                Text(error).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
            }
            composer
            if panel.isEnabled, thread?.asking != true {
                suggestions(thread)
            }
        }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: zoom.scale(8)) {
            VStack(alignment: .leading, spacing: zoom.scale(10)) {
                TextField(HomeCopy.pagePlaceholder, text: $panel.pageDraft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .zoomFont(size: 14)
                    .lineLimit(2...8)
                    .focused($composerFocused)
                    .onSubmit { Task { await panel.ask() } }
                    .disabled(!panel.isEnabled)
                HStack(spacing: zoom.scale(8)) {
                    Spacer(minLength: 0)
                    Button { dictate() } label: {
                        Image(systemName: "mic").zoomFont(size: 14).zoomFrame(width: 30, height: 30)
                    }
                    .buttonStyle(NavButtonStyle(kind: .icon))
                    .help(HomeCopy.dictate)
                    .accessibilityLabel(HomeCopy.dictate)
                    .disabled(!panel.isEnabled)
                    Button { Task { await panel.ask() } } label: {
                        Image(systemName: "arrow.up").zoomFont(size: 13, weight: .semibold)
                            .zoomFrame(width: 30, height: 30)
                    }
                    .buttonStyle(NavButtonStyle(kind: .icon, isSelected: panel.canAsk))
                    .help(HomeCopy.send)
                    .accessibilityLabel(HomeCopy.send)
                    .disabled(!panel.canAsk)
                    .keyboardShortcut(.return, modifiers: .command)
                }
            }
            .padding(zoom.scale(14))
            .background(RoundedRectangle(cornerRadius: 12).fill(CloudTheme.card))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(composerFocused ? CloudTheme.primary : CloudTheme.input, lineWidth: 1))
            if panel.isEnabled {
                Text(HomeCopy.pageScope).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            } else {
                HStack(spacing: zoom.scale(10)) {
                    Text(panel.error ?? HomeCopy.off).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    Spacer(minLength: 0)
                    Button(HomeCopy.turnOn) { Task { await panel.setEnabled(true) } }
                        .buttonStyle(AgentRelayPrimaryButtonStyle())
                        .disabled(panel.isSettingPending || panel.state?.enabledByEnvironment == true)
                }
            }
        }
    }

    /// macOS Dictation types into the focused composer: nothing is sent
    /// until the person presses Send, and the words never leave as audio.
    private func dictate() {
        composerFocused = true
        DispatchQueue.main.async {
            NSApp.sendAction(Selector(("startDictation:")), to: nil, from: nil)
        }
    }

    /// Skip's suggestions for Home, or the starting questions before it has
    /// any; one is asked at once.
    @ViewBuilder private func suggestions(_ thread: SkipPageThread?) -> some View {
        let shown = thread.map { $0.suggestions.isEmpty && $0.turns.isEmpty ? HomeCopy.suggestions : $0.suggestions }
            ?? HomeCopy.suggestions
        if !shown.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text(HomeCopy.suggestionsTitle).zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.secondary)
                ForEach(shown, id: \.self) { suggestion in
                    SuggestionButton(text: suggestion) { Task { await panel.ask(suggestion) } }
                }
            }
        }
    }
}
