import SwiftUI

/// "Ask about your agents" with the last word rotating through what Skip
/// can be asked about. The word slides up and fades out while the next one
/// slides up from below, and its width follows the word so "Ask about your"
/// stays put. Reduce Motion turns the animation off. Accessibility reads the
/// fixed heading. `gtk/src/ui/skip_panel.rs` (`rotating_heading`) matches it.
struct HomeRotatingHeading: View {
    @Environment(\.uiZoom) private var zoom
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var index = 0
    @State private var widths: [String: CGFloat] = [:]

    private enum Place { case shown, gone, next }
    private static let curve = Animation.timingCurve(0.2, 0, 0, 1, duration: 0.5)
    private static let widthCurve = Animation.timingCurve(0.2, 0, 0, 1, duration: 0.4)

    var body: some View {
        let words = HomeCopy.headingWords
        let height = zoom.scale(32)
        HStack(spacing: zoom.scale(10)) {
            BrandMarkView(width: 28)
            HStack(spacing: 0) {
                Text(HomeCopy.headingLead + " ").foregroundStyle(CloudTheme.foreground)
                ZStack(alignment: .topLeading) {
                    ForEach(Array(words.enumerated()), id: \.offset) { offset, word in
                        let place = place(offset, count: words.count)
                        Text(word).fixedSize()
                            .foregroundStyle(CloudTheme.ring)
                            .offset(y: place == .shown ? 0 : (place == .gone ? -0.7 : 0.7) * height)
                            .animation(place == .next || reduceMotion ? nil : Self.curve, value: index)
                            .opacity(place == .shown ? 1 : 0)
                            .animation(place == .next || reduceMotion ? nil : .easeInOut(duration: 0.4), value: index)
                    }
                }
                .frame(width: (widths[words[index]] ?? 0) + 1, height: height, alignment: .topLeading)
                .clipped()
                .animation(reduceMotion ? nil : Self.widthCurve, value: index)
                .background(alignment: .topLeading) {
                    // Each word's width, measured off screen.
                    ZStack {
                        ForEach(words, id: \.self) { word in
                            Text(word).fixedSize().onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { widths[word] = ceil($0) }
                        }
                    }
                    .hidden()
                }
            }
            .zoomFont(size: 24, weight: .medium)
            .frame(height: height)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(HomeCopy.heading)
        .accessibilityAddTraits(.isHeader)
        .task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2.6))
                if Task.isCancelled { break }
                index = (index + 1) % words.count
            }
        }
    }

    private func place(_ offset: Int, count: Int) -> Place {
        if offset == index { return .shown }
        return offset == (index - 1 + count) % count ? .gone : .next
    }
}

/// A row on Home's Suggestions list or in the + menu: a hover background, and
/// a trailing arrow or chevron. `revealTrailing` shows it only on hover or
/// focus, as Suggestions do.
struct AskRowStyle: ButtonStyle {
    var minHeight: CGFloat = 40
    var horizontalPadding: CGFloat = 12
    var trailing: String?
    var trailingColor: Color = CloudTheme.secondary
    var revealTrailing = false

    func makeBody(configuration: Configuration) -> some View {
        RowBody(configuration: configuration, style: self)
    }

    private struct RowBody: View {
        let configuration: Configuration
        let style: AskRowStyle
        @Environment(\.isEnabled) private var enabled
        @Environment(\.isFocused) private var focused
        @Environment(\.uiZoom) private var zoom
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @State private var hovered = false

        var body: some View {
            let active = enabled && (hovered || focused)
            HStack(spacing: zoom.scale(10)) {
                configuration.label.frame(maxWidth: .infinity, alignment: .leading)
                if let trailing = style.trailing {
                    Image(systemName: trailing).zoomFont(size: 12, weight: .medium)
                        .zoomFrame(width: 14)
                        .foregroundStyle(style.trailingColor)
                        .opacity(style.revealTrailing && !active ? 0 : 1)
                        .animation(reduceMotion ? nil : .easeInOut(duration: 0.12), value: active)
                        .accessibilityHidden(true)
                }
            }
            .foregroundStyle(CloudTheme.foreground)
            .zoomPadding(.horizontal, style.horizontalPadding)
            .zoomFrame(minHeight: style.minHeight)
            .background(active || (configuration.isPressed && enabled) ? CloudTheme.muted : .clear,
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            .opacity(enabled ? 1 : 0.45)
            .onHover { hovered = $0 }
            .actionCursor()
        }
    }
}

/// One Suggestions row: a muted 16-point symbol, then the words.
struct HomeSuggestionLabel: View {
    let icon: String
    let text: String
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        HStack(spacing: zoom.scale(10)) {
            Image(systemName: icon).zoomFont(size: 14).zoomFrame(width: 16)
                .foregroundStyle(CloudTheme.secondary).accessibilityHidden(true)
            Text(verbatim: text).zoomFont(size: 14).multilineTextAlignment(.leading).lineLimit(2)
        }
    }
}

/// A chosen context above the draft: its kind's symbol, its name and ×.
struct AskContextChip: View {
    let scope: OrchestratorScopeView
    let remove: () -> Void
    @Environment(\.uiZoom) private var zoom

    var body: some View {
        HStack(spacing: zoom.scale(6)) {
            Image(systemName: AskContextKind.icon(forScope: scope.kind)).zoomFont(size: 10)
                .foregroundStyle(CloudTheme.secondary).accessibilityHidden(true)
            Text(verbatim: Self.short(scope.title)).zoomFont(size: 12, weight: .medium).lineLimit(1)
                .help(scope.title)
            Button(action: remove) {
                Image(systemName: "xmark").zoomFont(size: 8, weight: .semibold).zoomFrame(width: 16, height: 16)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
            .accessibilityLabel("Remove \(scope.kind.lowercased()) \(scope.title)")
        }
        .zoomPadding(.leading, 8).zoomPadding(.trailing, 4)
        .zoomFrame(height: 24)
        .background(CloudTheme.muted, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).stroke(CloudTheme.border, lineWidth: 1))
    }
}

extension AskContextChip {
    /// A chip stays about 240 points wide at most, as in the design.
    static func short(_ title: String) -> String {
        title.count > 36 ? String(title.prefix(35)) + "…" : title
    }
}

/// What a chip needs from an `OrchestratorScope`.
struct OrchestratorScopeView {
    let kind: String
    let title: String
}

/// The + button: an × while its menu is open.
struct AskPlusButton: View {
    @Binding var tray: AskTrayState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button {
            tray.kind = nil; tray.search = ""; tray.open.toggle()
        } label: {
            Image(systemName: "plus").zoomFont(size: 16)
                .rotationEffect(.degrees(tray.open ? 45 : 0))
                .animation(reduceMotion ? nil : .timingCurve(0.2, 0, 0, 1, duration: 0.24), value: tray.open)
                .zoomFrame(width: 32, height: 32)
        }
        .buttonStyle(NavButtonStyle(kind: .icon, isSelected: tray.open))
        .help(HomeCopy.addContext)
        .accessibilityLabel(HomeCopy.addContext)
        .accessibilityValue(tray.open ? "Expanded" : "Collapsed")
    }
}
