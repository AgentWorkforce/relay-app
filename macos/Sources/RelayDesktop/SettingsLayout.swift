import SwiftUI

private struct SettingsLayoutKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var prototypeSettingsLayout: Bool {
        get { self[SettingsLayoutKey.self] }
        set { self[SettingsLayoutKey.self] = newValue }
    }
}

struct SettingsSegmentStyle: ButtonStyle {
    var selected = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.zoomFont(size: 13)
            .foregroundStyle(selected ? CloudTheme.foreground : CloudTheme.secondary)
            .zoomPadding(.horizontal, 10).zoomFrame(height: 24)
            .background(selected ? CloudTheme.background : configuration.isPressed ? CloudTheme.tableHover : .clear,
                        in: RoundedRectangle(cornerRadius: 6))
            .opacity(enabled ? 1 : 0.35)
    }
}
