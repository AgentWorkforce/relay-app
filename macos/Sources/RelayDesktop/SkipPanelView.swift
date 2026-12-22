import RelayDesktopCore
import SwiftUI

/// The Skip panel at the window's trailing edge: a rail while collapsed, a
/// column beside the page while expanded, or the whole window. Skip
/// summarizes the page shown on its own and answers questions about it.
struct SkipPanelView: View {
    @Bindable var panel: SkipPanelModel
    @Environment(\.uiZoom) private var zoom
    @State private var showsAbout = false

    /// The expanded column's width at 100%.
    static let columnWidth: CGFloat = 380
    static let railWidth: CGFloat = 44

    var body: some View {
        Group {
            if panel.layout == .collapsed {
                rail
            } else {
                column
            }
        }
        .background(CloudTheme.sidebar)
        .overlay(alignment: .leading) {
            if panel.layout != .fullWindow {
                Rectangle().fill(CloudTheme.border).frame(width: 1)
            }
        }
    }

    // MARK: Rail

    private var rail: some View {
        VStack(spacing: 8) {
            Button { panel.layout = .expanded } label: {
                SkipMark(size: zoom.scale(26))
            }
            .buttonStyle(.plain)
            .help(SkipPanelCopy.expand)
            .accessibilityLabel(SkipPanelCopy.expand)
            Spacer()
        }
        .zoomPadding(.top, 44)
        .frame(width: zoom.scale(Self.railWidth))
        .frame(maxHeight: .infinity)
    }

    // MARK: Column

    private var column: some View {
        VStack(spacing: 0) {
            header
            Divider().overlay(CloudTheme.border)
            content
            Divider().overlay(CloudTheme.border)
            composer
        }
        .frame(width: panel.layout == .expanded ? zoom.scale(Self.columnWidth) : nil)
        .frame(maxWidth: panel.layout == .fullWindow ? .infinity : nil, maxHeight: .infinity)
    }

    private var header: some View {
        HStack(spacing: 10) {
            SkipMark(size: zoom.scale(28))
            VStack(alignment: .leading, spacing: 1) {
                Text(SkipPanelCopy.title).zoomFont(size: 14, weight: .semibold)
                Text(panel.page?.title ?? SkipPanelCopy.onThisPage)
                    .zoomFont(size: 11)
                    .foregroundStyle(CloudTheme.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 8)
            if panel.isAsking { ProgressView().controlSize(.small) }
            iconButton("arrow.clockwise", help: SkipPanelCopy.refresh) {
                Task { await panel.summarize() }
            }
            .disabled(panel.page == nil || panel.isAsking)
            iconButton("info.circle", help: SkipPanelCopy.about) { showsAbout.toggle() }
                .popover(isPresented: $showsAbout, arrowEdge: .bottom) {
                    ScrollView { SkipIntro(panel: panel, examples: false).padding(zoom.scale(24)) }
                        .frame(width: zoom.scale(400), height: zoom.scale(520))
                }
            iconButton(
                panel.layout == .fullWindow ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                help: panel.layout == .fullWindow ? SkipPanelCopy.exitFullWindow : SkipPanelCopy.fullWindow
            ) {
                panel.layout = panel.layout == .fullWindow ? .expanded : .fullWindow
            }
            iconButton("sidebar.trailing", help: SkipPanelCopy.collapse) { panel.layout = .collapsed }
        }
        // Clear of the traffic lights when the panel fills the window.
        .padding(.leading, panel.layout == .fullWindow ? zoom.scale(78) : zoom.scale(14))
        .padding(.trailing, zoom.scale(10))
        .frame(height: zoom.scale(52))
    }

    private func iconButton(_ symbol: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .zoomFont(size: 13)
                .foregroundStyle(CloudTheme.secondary)
                .frame(width: zoom.scale(26), height: zoom.scale(26))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(help)
    }

    // MARK: Content

    @ViewBuilder private var content: some View {
        if panel.page == nil {
            ScrollView {
                VStack(spacing: 10) {
                    Text(SkipPanelCopy.noPage)
                        .zoomFont(size: 13)
                        .foregroundStyle(CloudTheme.secondary)
                        .multilineTextAlignment(.center)
                    Divider().overlay(CloudTheme.border).zoomPadding(.vertical, 12)
                    SkipIntro(panel: panel, examples: false)
                }
                .padding(zoom.scale(20))
            }
        } else {
            conversation
        }
    }

    private var conversation: some View {
        let thread = panel.thread
        let turns = thread?.turns ?? []
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: zoom.scale(14)) {
                    summaryCard(thread)
                    if let actions = thread?.actions, !actions.isEmpty, thread?.asking != true {
                        actionList(actions)
                    }
                    ForEach(Array(turns.enumerated()), id: \.offset) { _, turn in
                        SkipTurnRow(turn: turn)
                    }
                    ForEach(Array((thread?.done ?? []).enumerated()), id: \.offset) { _, line in
                        Label(line, systemImage: "arrow.turn.down.right")
                            .zoomFont(size: 12)
                            .foregroundStyle(CloudTheme.secondary)
                    }
                    if thread?.asking == true, thread?.summary != nil {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.mini)
                            Text(SkipPanelCopy.thinking).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        }
                    }
                    if let error = thread?.error {
                        Text(error)
                            .zoomFont(size: 12)
                            .foregroundStyle(CloudTheme.warning)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if thread?.asking != true, let suggestions = suggestions(thread) {
                        suggestionList(suggestions)
                    }
                    Color.clear.frame(height: 1).id(Self.bottom)
                }
                .padding(.horizontal, zoom.scale(16))
                .padding(.vertical, zoom.scale(14))
                .frame(maxWidth: readableWidth.map { $0 + zoom.scale(32) })
                .frame(maxWidth: .infinity)
            }
            .onChange(of: turns.count) { _, _ in
                withAnimation { proxy.scrollTo(Self.bottom, anchor: .bottom) }
            }
        }
    }

    @ViewBuilder private func summaryCard(_ thread: SkipPageThread?) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "doc.text.magnifyingglass").zoomFont(size: 12).foregroundStyle(CloudTheme.primary)
                Text(SkipPanelCopy.onThisPage)
                    .zoomFont(size: 11, weight: .semibold)
                    .foregroundStyle(CloudTheme.secondary)
                    .textCase(.uppercase)
            }
            if let summary = thread?.summary {
                ChatMarkdownView(SkipReply.visibleText(summary), conversation: true)
                    .textSelection(.enabled)
            } else if thread?.error == nil {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text(SkipPanelCopy.reading).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
            }
        }
        .padding(zoom.scale(12))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.card))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: 1))
    }

    /// Skip's own suggestions, else the stock questions under a summary
    /// nobody has asked about yet.
    private func suggestions(_ thread: SkipPageThread?) -> [String]? {
        guard let thread, thread.summary != nil else { return nil }
        if !thread.suggestions.isEmpty { return thread.suggestions }
        return thread.turns.isEmpty ? SkipPanelCopy.examples : nil
    }

    private func actionList(_ actions: [SkipAppAction]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(SkipPanelCopy.actionsTitle)
                .zoomFont(size: 11, weight: .semibold)
                .foregroundStyle(CloudTheme.secondary)
                .textCase(.uppercase)
            ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                Button { panel.run(action) } label: {
                    Label(SkipPanelCopy.label(action), systemImage: "arrow.up.forward.app")
                        .zoomFont(size: 12)
                }
                .buttonStyle(.link)
            }
        }
    }

    private func suggestionList(_ suggestions: [String]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(SkipPanelCopy.suggestionsTitle)
                .zoomFont(size: 11, weight: .semibold)
                .foregroundStyle(CloudTheme.secondary)
                .textCase(.uppercase)
            ForEach(suggestions, id: \.self) { suggestion in
                SuggestionButton(text: suggestion) { Task { await panel.ask(suggestion) } }
            }
        }
    }

    private static let bottom = "skip-bottom"

    /// A centered reading column when the panel fills the window.
    private var readableWidth: CGFloat? {
        panel.layout == .fullWindow ? zoom.scale(760) : nil
    }

    // MARK: Composer

    private var composer: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField(SkipPanelCopy.placeholder, text: $panel.pageDraft, axis: .vertical)
                .textFieldStyle(.plain)
                .zoomFont(size: 13)
                .lineLimit(1...6)
                .padding(.horizontal, zoom.scale(10))
                .padding(.vertical, zoom.scale(8))
                .background(RoundedRectangle(cornerRadius: 8).fill(CloudTheme.card))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.input, lineWidth: 1))
                .onSubmit { Task { await panel.ask() } }
                .disabled(panel.page == nil)
            Button {
                Task { await panel.ask() }
            } label: {
                Image(systemName: "arrow.up").zoomFont(size: 13, weight: .semibold)
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle())
            .disabled(!panel.canAsk)
            .help(SkipPanelCopy.send)
            .accessibilityLabel(SkipPanelCopy.send)
        }
        .padding(zoom.scale(12))
        .frame(maxWidth: readableWidth.map { $0 + zoom.scale(24) })
        .frame(maxWidth: .infinity)
    }
}

/// A question to ask with one click.
struct SuggestionButton: View {
    let text: String
    let action: () -> Void
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        Button(action: action) {
            Text(text)
                .zoomFont(size: 12)
                .multilineTextAlignment(.leading)
                .padding(.horizontal, zoom.scale(10))
                .padding(.vertical, zoom.scale(6))
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 8).fill(CloudTheme.card))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.border, lineWidth: 1))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// What Skip is and what it can do; with `examples`, questions to ask
/// about the page with one click.
struct SkipIntro: View {
    let panel: SkipPanelModel
    let examples: Bool
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        VStack(alignment: .leading, spacing: zoom.scale(22)) {
            VStack(alignment: .leading, spacing: zoom.scale(12)) {
                HStack(spacing: 12) {
                    SkipMark(size: zoom.scale(36))
                    Text(SkipPanelCopy.aboutTitle)
                        .zoomFont(size: 15, weight: .semibold)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Text(SkipPanelCopy.aboutBody)
                    .zoomFont(size: 13)
                    .lineSpacing(zoom.scale(3))
                    .foregroundStyle(CloudTheme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: zoom.scale(16)) {
                sectionTitle(SkipPanelCopy.abilitiesTitle)
                ForEach(SkipPanelCopy.abilities, id: \.title) { ability in
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Image(systemName: ability.symbol)
                            .zoomFont(size: 14)
                            .foregroundStyle(CloudTheme.primary)
                            .frame(width: zoom.scale(20))
                        VStack(alignment: .leading, spacing: zoom.scale(4)) {
                            Text(ability.title).zoomFont(size: 13, weight: .semibold)
                            Text(ability.detail)
                                .zoomFont(size: 12)
                                .lineSpacing(zoom.scale(2))
                                .foregroundStyle(CloudTheme.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
            if examples {
                VStack(alignment: .leading, spacing: zoom.scale(8)) {
                    sectionTitle(SkipPanelCopy.examplesTitle)
                    ForEach(SkipPanelCopy.examples, id: \.self) { example in
                        SuggestionButton(text: example) { Task { await panel.ask(example) } }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func sectionTitle(_ text: String) -> some View {
        Text(text)
            .zoomFont(size: 11, weight: .semibold)
            .tracking(0.6)
            .foregroundStyle(CloudTheme.secondary)
            .textCase(.uppercase)
    }
}

/// Skip's mark: a sparkle in the primary color.
struct SkipMark: View {
    let size: CGFloat

    var body: some View {
        Image(systemName: "sparkles")
            .font(.system(size: size * 0.5, weight: .semibold))
            .foregroundStyle(CloudTheme.primary)
            .frame(width: size, height: size)
            .background(Circle().fill(CloudTheme.hover))
    }
}

/// A question on the trailing side, or Skip's answer in Markdown, its
/// `[S3]` citations links that open the session.
struct SkipTurnRow: View {
    let turn: SkipTurn
    @Environment(\.uiZoom) private var zoom
    @Environment(AppModel.self) private var model

    private var mine: Bool { turn.role == "user" }

    var body: some View {
        VStack(alignment: mine ? .trailing : .leading, spacing: 4) {
            Text(mine ? SkipPanelCopy.you : SkipPanelCopy.skip)
                .zoomFont(size: 11, weight: .medium)
                .foregroundStyle(CloudTheme.secondary)
            Group {
                if mine {
                    Text(turn.content).zoomFont(size: 13).textSelection(.enabled)
                } else {
                    ChatMarkdownView(SkipCitations.linked(SkipReply.visibleText(turn.content),
                                                          references: model.skipPanel.thread?.references ?? [:]),
                                     conversation: true)
                        .textSelection(.enabled)
                        .environment(\.openURL, OpenURLAction { url in
                            guard let key = SkipCitations.key(url) else { return .systemAction }
                            model.openSkipCitation(key)
                            return .handled
                        })
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, zoom.scale(12))
            .padding(.vertical, zoom.scale(9))
            .background(RoundedRectangle(cornerRadius: 10).fill(mine ? CloudTheme.hover : CloudTheme.card))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: mine ? 0 : 1))
        }
        .frame(maxWidth: .infinity, alignment: mine ? .trailing : .leading)
        .padding(mine ? .leading : .trailing, zoom.scale(28))
    }
}

/// A Skip reply as text: a trailing `SKIP_APP_TASK` line is task-card data
/// for the task card's owner, not words to show.
enum SkipReply {
    static func visibleText(_ text: String) -> String {
        var lines = text.components(separatedBy: "\n")
        while let last = lines.last, last.trimmingCharacters(in: .whitespaces).isEmpty { lines.removeLast() }
        if let last = lines.last, last.hasPrefix("SKIP_APP_TASK ") { lines.removeLast() }
        return lines.joined(separator: "\n")
    }
}

/// The call under Home's composer: what it is doing, a request waiting for
/// the person's yes, and hanging up.
struct SkipCallStrip: View {
    let call: SkipCallModel
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        if call.isOnCall || call.error != nil {
            VStack(alignment: .leading, spacing: zoom.scale(8)) {
                if call.isOnCall {
                    HStack(spacing: 8) {
                        Image(systemName: "waveform").foregroundStyle(CloudTheme.primary)
                        Text(call.status ?? SkipVoiceCopy.listening)
                            .zoomFont(size: 12)
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 8)
                        if let started = call.startedAt {
                            Text(started, style: .timer)
                                .zoomFont(size: 12)
                                .monospacedDigit()
                                .foregroundStyle(CloudTheme.secondary)
                        }
                        Button(SkipVoiceCopy.hangUp, role: .destructive) { Task { await call.end() } }
                            .controlSize(.small)
                    }
                }
                if let confirmation = call.confirmation {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(SkipVoiceCopy.confirmTitle).zoomFont(size: 12, weight: .semibold)
                        Text("“\(confirmation.text)”")
                            .zoomFont(size: 12)
                            .fixedSize(horizontal: false, vertical: true)
                        HStack {
                            Button(SkipVoiceCopy.confirm) { call.confirm() }
                                .buttonStyle(AgentRelayPrimaryButtonStyle())
                            Button(SkipVoiceCopy.cancel) { call.decline() }
                        }
                        .controlSize(.small)
                    }
                }
                if let error = call.error {
                    Text(error)
                        .zoomFont(size: 12)
                        .foregroundStyle(CloudTheme.warning)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
            .padding(.horizontal, zoom.scale(14))
            .padding(.vertical, zoom.scale(10))
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(CloudTheme.card)
        }
    }
}
