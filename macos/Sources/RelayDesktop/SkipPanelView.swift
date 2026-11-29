import RelayDesktopCore
import SwiftUI

/// The Skip panel at the window's trailing edge: a rail while collapsed, a
/// column beside the page while expanded, or the whole window. It shows the
/// signed-in person's General conversation with Skip only.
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
            if panel.state?.access == .granted {
                Divider().overlay(CloudTheme.border)
                composer
            }
        }
        .frame(width: panel.layout == .expanded ? zoom.scale(Self.columnWidth) : nil)
        .frame(maxWidth: panel.layout == .fullWindow ? .infinity : nil, maxHeight: .infinity)
    }

    private var header: some View {
        HStack(spacing: 10) {
            SkipMark(size: zoom.scale(28))
            VStack(alignment: .leading, spacing: 1) {
                Text(SkipPanelCopy.title).zoomFont(size: 14, weight: .semibold)
                Text(SkipPanelCopy.subtitle).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            }
            Spacer(minLength: 8)
            if panel.isRefreshing { ProgressView().controlSize(.small) }
            iconButton("info.circle", help: SkipPanelCopy.about) { showsAbout.toggle() }
                .popover(isPresented: $showsAbout, arrowEdge: .bottom) {
                    ScrollView { SkipIntro(panel: panel, examples: panel.state?.access == .granted) }
                        .frame(width: zoom.scale(360), height: zoom.scale(460))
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
        switch panel.state?.access {
        case .granted:
            conversation
        case .signedOut:
            placeholder(SkipPanelCopy.signedOut, symbol: "person.crop.circle.badge.exclamationmark")
        case .refused:
            placeholder(SkipPanelCopy.refused, symbol: "lock")
        case .unavailable:
            placeholder(SkipPanelCopy.unavailable, symbol: "icloud.slash")
        // A read that fell short says why instead of loading forever.
        case .pending where panel.state?.notice != nil:
            placeholder(panel.state?.notice ?? "", symbol: "exclamationmark.circle")
        case .pending, .off, nil:
            VStack(spacing: 10) {
                Spacer()
                ProgressView().controlSize(.small)
                Text(SkipPanelCopy.pending).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                Spacer()
            }
            .frame(maxWidth: .infinity)
            .padding(zoom.scale(20))
        }
    }

    /// Why nothing shows, with what Skip is under it.
    private func placeholder(_ text: String, symbol: String) -> some View {
        ScrollView {
            VStack(spacing: 10) {
                Image(systemName: symbol).zoomFont(size: 22).foregroundStyle(CloudTheme.secondary)
                Text(text)
                    .zoomFont(size: 13)
                    .foregroundStyle(CloudTheme.secondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Divider().overlay(CloudTheme.border).zoomPadding(.vertical, 12)
                SkipIntro(panel: panel, examples: false)
            }
            .padding(zoom.scale(20))
            .frame(maxWidth: readableWidth.map { $0 + zoom.scale(40) })
            .frame(maxWidth: .infinity)
        }
    }

    private func noticeText(_ notice: String) -> some View {
        Text(notice)
            .zoomFont(size: 12)
            .foregroundStyle(CloudTheme.warning)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var conversation: some View {
        let state = panel.state
        let messages = state?.messages ?? []
        let outbox = state?.outbox ?? []
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: zoom.scale(14)) {
                    if state?.hasEarlier == true {
                        Button {
                            Task { await panel.loadEarlier() }
                        } label: {
                            HStack(spacing: 6) {
                                if panel.isLoadingEarlier { ProgressView().controlSize(.mini) }
                                Text(SkipPanelCopy.earlier).zoomFont(size: 12)
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.link)
                        .disabled(panel.isLoadingEarlier)
                    }
                    if messages.isEmpty && outbox.isEmpty {
                        SkipIntro(panel: panel, examples: true).zoomPadding(.top, 8)
                    }
                    ForEach(messages, id: \.messageId) { message in
                        SkipMessageRow(message: message, readable: readableWidth)
                    }
                    ForEach(outbox, id: \.clientId) { outgoing in
                        SkipOutgoingRow(outgoing: outgoing, readable: readableWidth, panel: panel)
                    }
                    if let notice = state?.notice { noticeText(notice).frame(maxWidth: .infinity) }
                    if let error = panel.error { noticeText(error).frame(maxWidth: .infinity) }
                    Color.clear.frame(height: 1).id(Self.bottom)
                }
                .padding(.horizontal, zoom.scale(16))
                .padding(.vertical, zoom.scale(14))
                .frame(maxWidth: readableWidth.map { $0 + zoom.scale(32) })
                .frame(maxWidth: .infinity)
            }
            .onAppear { proxy.scrollTo(Self.bottom, anchor: .bottom) }
            .onChange(of: messages.last?.messageId) { _, _ in
                withAnimation { proxy.scrollTo(Self.bottom, anchor: .bottom) }
            }
            .onChange(of: outbox.count) { _, _ in
                withAnimation { proxy.scrollTo(Self.bottom, anchor: .bottom) }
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
            TextField(SkipPanelCopy.placeholder, text: $panel.draft, axis: .vertical)
                .textFieldStyle(.plain)
                .zoomFont(size: 13)
                .lineLimit(1...6)
                .padding(.horizontal, zoom.scale(10))
                .padding(.vertical, zoom.scale(8))
                .background(RoundedRectangle(cornerRadius: 8).fill(CloudTheme.card))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.input, lineWidth: 1))
                .onSubmit { Task { await panel.send() } }
            Button {
                Task { await panel.send() }
            } label: {
                if panel.isSending {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: "arrow.up").zoomFont(size: 13, weight: .semibold)
                }
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle())
            .disabled(!panel.canSend)
            .help(SkipPanelCopy.send)
            .accessibilityLabel(SkipPanelCopy.send)
        }
        .padding(zoom.scale(12))
        .frame(maxWidth: readableWidth.map { $0 + zoom.scale(24) })
        .frame(maxWidth: .infinity)
    }
}

/// What Skip is and what it can do, with questions that fill the message
/// box when `examples` (only once the person can send).
struct SkipIntro: View {
    let panel: SkipPanelModel
    let examples: Bool
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        VStack(alignment: .leading, spacing: zoom.scale(14)) {
            HStack(spacing: 10) {
                SkipMark(size: zoom.scale(32))
                Text(SkipPanelCopy.aboutTitle)
                    .zoomFont(size: 14, weight: .semibold)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(SkipPanelCopy.aboutBody)
                .zoomFont(size: 13)
                .foregroundStyle(CloudTheme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Text(SkipPanelCopy.abilitiesTitle)
                .zoomFont(size: 11, weight: .semibold)
                .foregroundStyle(CloudTheme.secondary)
                .textCase(.uppercase)
            ForEach(SkipPanelCopy.abilities, id: \.title) { ability in
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: ability.symbol)
                        .zoomFont(size: 13)
                        .foregroundStyle(CloudTheme.primary)
                        .frame(width: zoom.scale(18))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(ability.title).zoomFont(size: 13, weight: .medium)
                        Text(ability.detail)
                            .zoomFont(size: 12)
                            .foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            if examples {
                Text(SkipPanelCopy.examplesTitle)
                    .zoomFont(size: 11, weight: .semibold)
                    .foregroundStyle(CloudTheme.secondary)
                    .textCase(.uppercase)
                ForEach(SkipPanelCopy.examples, id: \.self) { example in
                    Button { panel.draft = example } label: {
                        Text(example)
                            .zoomFont(size: 12)
                            .multilineTextAlignment(.leading)
                            .padding(.horizontal, zoom.scale(10))
                            .padding(.vertical, zoom.scale(6))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 8).fill(CloudTheme.card))
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.border, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(zoom.scale(4))
        .frame(maxWidth: .infinity, alignment: .leading)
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

/// One message: Skip's on the leading side in Markdown, the person's on the
/// trailing side with where it is.
private struct SkipMessageRow: View {
    let message: SkipMessage
    let readable: CGFloat?
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        VStack(alignment: message.mine ? .trailing : .leading, spacing: 4) {
            Text(message.mine ? SkipPanelCopy.you : SkipPanelCopy.skip)
                .zoomFont(size: 11, weight: .medium)
                .foregroundStyle(CloudTheme.secondary)
            Group {
                if message.mine {
                    Text(message.text).zoomFont(size: 13).textSelection(.enabled)
                } else {
                    ChatMarkdownView(SkipReply.visibleText(message.text), conversation: true)
                        .textSelection(.enabled)
                }
            }
            .padding(.horizontal, zoom.scale(12))
            .padding(.vertical, zoom.scale(9))
            .background(
                RoundedRectangle(cornerRadius: 10)
                    .fill(message.mine ? CloudTheme.hover : CloudTheme.card)
            )
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(CloudTheme.border, lineWidth: message.mine ? 0 : 1))
            if message.mine, let status = message.status {
                Text(SkipPanelCopy.status(status))
                    .zoomFont(size: 11)
                    .foregroundStyle(status == .failed ? CloudTheme.danger : CloudTheme.secondary)
            }
        }
        .frame(maxWidth: .infinity, alignment: message.mine ? .trailing : .leading)
        .padding(message.mine ? .leading : .trailing, zoom.scale(28))
    }
}

/// A message not yet in the conversation, with Retry and Discard once it
/// was refused.
private struct SkipOutgoingRow: View {
    let outgoing: SkipOutgoing
    let readable: CGFloat?
    let panel: SkipPanelModel
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            Text(SkipPanelCopy.you)
                .zoomFont(size: 11, weight: .medium)
                .foregroundStyle(CloudTheme.secondary)
            Text(outgoing.text)
                .zoomFont(size: 13)
                .padding(.horizontal, zoom.scale(12))
                .padding(.vertical, zoom.scale(9))
                .background(RoundedRectangle(cornerRadius: 10).fill(CloudTheme.hover.opacity(0.6)))
            HStack(spacing: 8) {
                switch outgoing.state {
                case .sending:
                    Text(SkipPanelCopy.sending).foregroundStyle(CloudTheme.secondary)
                case .retrying:
                    Text(SkipPanelCopy.retrying).foregroundStyle(CloudTheme.secondary)
                case .failed:
                    Text(outgoing.error.map { "\(SkipPanelCopy.failed): \($0)" } ?? SkipPanelCopy.failed)
                        .foregroundStyle(CloudTheme.danger)
                    Button(SkipPanelCopy.retry) { Task { await panel.retry(outgoing) } }.buttonStyle(.link)
                    Button(SkipPanelCopy.discard) { Task { await panel.discard(outgoing) } }.buttonStyle(.link)
                }
            }
            .zoomFont(size: 11)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.leading, zoom.scale(28))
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
