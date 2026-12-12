import RelayDesktopCore
import SwiftUI

/// The prototype's session avatar: a neutral avatar with the provider badge.
struct SessionTableBadge: View {
    let source: String
    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            Circle().fill(.white).zoomFrame(width: 18, height: 18)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            AgentIconView(source: source == "claude-code" || source == "claudecode" ? "claude" : source, size: 14)
                .background(Circle().fill(CloudTheme.background).zoomPadding(-2))
                .clipShape(Circle())
                .overlay(Circle().stroke(.white, lineWidth: 1.5))
        }.zoomFrame(width: 24, height: 24).accessibilityHidden(true)
    }
}

struct SessionTableActivity: View {
    let status: String
    private var active: Bool { ["working", "active"].contains(status.lowercased()) }
    private var idle: Bool { status.lowercased() == "idle" }
    private var archived: Bool { status.lowercased() == "archived" }
    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(archived ? .clear : active ? CloudTheme.success : idle ? Color(red: 0.47, green: 0.67, blue: 0.58) : CloudTheme.placeholder)
                .overlay(Circle().stroke(archived ? CloudTheme.placeholder : .clear, lineWidth: 1.5))
                .zoomFrame(width: 7, height: 7)
                .background(Circle().fill(active ? CloudTheme.success.opacity(0.25) : .clear).zoomPadding(-3))
            Text(active ? "Active" : status.capitalized).lineLimit(1)
                .foregroundStyle(active ? CloudTheme.foreground : CloudTheme.secondary)
        }
    }
}

struct SessionTableCheckboxStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            RoundedRectangle(cornerRadius: 2.5)
                .fill(configuration.isOn ? CloudTheme.primary : .clear)
                .overlay(RoundedRectangle(cornerRadius: 2.5).stroke(CloudTheme.foreground.opacity(0.32), lineWidth: 1))
                .overlay {
                    if configuration.isOn { Image(systemName: "checkmark").zoomFont(size: 8, weight: .bold).foregroundStyle(CloudTheme.background) }
                }
                .zoomFrame(width: 11, height: 11).zoomFrame(width: 28, height: 28, alignment: .leading)
                .contentShape(Rectangle())
        }.buttonStyle(.plain)
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.checkbox) }
    }
}

struct SessionTableSwitchStyle: ToggleStyle {
    @Environment(\.isEnabled) private var isEnabled
    /// Messages are not available for the row: dimmed further than a
    /// switch that is only disabled.
    var unavailable = false
    func makeBody(configuration: Configuration) -> some View {
        // Dim each fill rather than the whole switch, and drop the knob's
        // shadow when dimmed: a translucent group or a shadow per row is
        // composited offscreen, which made a page of unavailable rows take
        // seconds to draw.
        let alpha = (isEnabled ? 1 : 0.4) * (unavailable ? 0.4 : 1)
        let shadow = alpha < 1 ? 0 : 1.0
        return Button { configuration.isOn.toggle() } label: {
            ZStack(alignment: configuration.isOn ? .trailing : .leading) {
                Capsule().fill((configuration.isOn ? CloudTheme.primary : CloudTheme.foreground.opacity(0.16)).opacity(alpha))
                Circle().fill(.white.opacity(alpha)).shadow(color: .black.opacity(0.2 * shadow), radius: shadow, y: 0.5 * shadow).zoomPadding(2)
            }.zoomFrame(width: 30, height: 18)
        }.buttonStyle(Undimmed())
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.switch) }
    }

    /// `.plain` dims a disabled label as one translucent group; the switch
    /// dims its own fills instead.
    private struct Undimmed: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View { configuration.label.contentShape(Capsule()) }
    }
}

struct SessionDisplayButtonStyle: ButtonStyle {
    var height: CGFloat = 32
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.zoomPadding(.horizontal, 12).zoomFrame(height: height)
            .foregroundStyle(CloudTheme.foreground)
            .background(configuration.isPressed ? CloudTheme.hover : CloudTheme.card, in: RoundedRectangle(cornerRadius: 8))
    }
}
