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
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            ZStack(alignment: configuration.isOn ? .trailing : .leading) {
                Capsule().fill(configuration.isOn ? CloudTheme.primary : CloudTheme.foreground.opacity(0.16))
                Circle().fill(.white).shadow(color: .black.opacity(0.2), radius: 1, y: 0.5).zoomPadding(2)
            }.zoomFrame(width: 30, height: 18)
        }.buttonStyle(.plain).opacity(isEnabled ? 1 : 0.4)
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.switch) }
    }
}

struct SessionDisplayButtonStyle: ButtonStyle {
    var height: CGFloat = 32
    /// Flat controls (Filter, the Orchestrator and Display above the table)
    /// show a fill only on hover or while on, as in the design.
    var flat = false
    var on = false
    func makeBody(configuration: Configuration) -> some View {
        Control(configuration: configuration, height: height, flat: flat, on: on)
    }
    private struct Control: View {
        let configuration: Configuration
        let height: CGFloat
        let flat: Bool
        let on: Bool
        @State private var hovered = false
        var body: some View {
            let fill = configuration.isPressed || (flat && (hovered || on)) ? CloudTheme.hover
                : flat ? Color.clear : CloudTheme.card
            configuration.label.zoomPadding(.horizontal, 12).zoomFrame(height: height)
                .foregroundStyle(CloudTheme.foreground)
                .background(fill, in: RoundedRectangle(cornerRadius: 8))
                .contentShape(Rectangle()).onHover { hovered = $0 }
        }
    }
}
