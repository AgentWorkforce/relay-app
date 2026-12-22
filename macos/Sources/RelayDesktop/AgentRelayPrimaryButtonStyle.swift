import AppKit
import SwiftUI

/// The primary action: an ink fill with the surface's color as its label
/// (desktop spec, Part A §6.3). It inverts with the theme.
enum AgentRelayButtonTheme {
    static let background = CloudTheme.foreground
    /// Ink at 90% over the surface.
    static let hover = Color(nsColor: NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            ? NSColor(srgbRed: 0xd7 / 255, green: 0xde / 255, blue: 0xe6 / 255, alpha: 1)
            : NSColor(srgbRed: 0x36 / 255, green: 0x3e / 255, blue: 0x43 / 255, alpha: 1)
    })
    static let foreground = CloudTheme.background
}

/// The signed-out screens' brand action, independent of the theme: the
/// compact web button's blue, 10/10/10/3 tail corners and dark border. The
/// sign-in screens keep it until they are restyled.
enum AgentRelayBrandButtonTheme {
    static let background = Color(red: 45 / 255, green: 106 / 255, blue: 156 / 255)
    // Darken on hover to retain 4.5:1 contrast with the white label.
    static let hover = Color(red: 38 / 255, green: 85 / 255, blue: 126 / 255)
    static let foreground = Color.white
    static let border = Color(red: 35 / 255, green: 73 / 255, blue: 105 / 255)
}

/// The tight bottom-left corner is part of the brand, not a per-screen option.
/// Buttons use the 10-point radius; larger surfaces such as the session
/// composer use 20 (Cloud's `--radius-bubble-lg`).
struct AgentRelayButtonShape: Shape {
    var radius: CGFloat = 10

    func path(in rect: CGRect) -> Path {
        let radius = min(self.radius, min(rect.width, rect.height) / 2)
        let tail = min(3, radius)
        let x = rect.minX, y = rect.minY, right = rect.maxX, bottom = rect.maxY
        var path = Path()
        path.move(to: CGPoint(x: x + radius, y: y))
        path.addLine(to: CGPoint(x: right - radius, y: y))
        path.addQuadCurve(to: CGPoint(x: right, y: y + radius), control: CGPoint(x: right, y: y))
        path.addLine(to: CGPoint(x: right, y: bottom - radius))
        path.addQuadCurve(to: CGPoint(x: right - radius, y: bottom), control: CGPoint(x: right, y: bottom))
        path.addLine(to: CGPoint(x: x + tail, y: bottom))
        path.addQuadCurve(to: CGPoint(x: x, y: bottom - tail), control: CGPoint(x: x, y: bottom))
        path.addLine(to: CGPoint(x: x, y: y + radius))
        path.addQuadCurve(to: CGPoint(x: x + radius, y: y), control: CGPoint(x: x, y: y))
        path.closeSubpath()
        return path
    }
}

/// Every primary action uses this style; only sizing may vary at call sites.
/// `brand` draws the signed-out screens' blue brand button instead.
struct AgentRelayPrimaryButtonStyle: ButtonStyle {
    var height: CGFloat = 28
    var horizontalPadding: CGFloat = 12
    var fontSize: CGFloat = 12
    var expands = false
    var brand = false

    func makeBody(configuration: Configuration) -> some View {
        PrimaryBody(configuration: configuration, style: self)
    }

    private struct PrimaryBody: View {
        let configuration: Configuration
        let style: AgentRelayPrimaryButtonStyle
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.isFocused) private var isFocused
        @State private var hovered = false
        private var pressed: Bool { isEnabled && configuration.isPressed }

        var body: some View {
            if style.brand { brandBody } else { primaryBody }
        }

        private var primaryBody: some View {
            let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
            return configuration.label
                .zoomFont(size: style.fontSize, weight: .medium)
                .foregroundStyle(AgentRelayButtonTheme.foreground)
                .zoomPadding(.horizontal, style.horizontalPadding)
                .zoomFrame(maxWidth: style.expands ? .infinity : nil, minHeight: style.height)
                .background(isEnabled && hovered ? AgentRelayButtonTheme.hover : AgentRelayButtonTheme.background, in: shape)
                .overlay(shape.fill(.black.opacity(pressed ? 0.08 : 0)))
                .overlay(shape.stroke(CloudTheme.ring, lineWidth: isFocused && isEnabled ? 2 : 0).zoomPadding(-2))
                .opacity(isEnabled ? 1 : 0.35)
                .contentShape(shape)
                .onHover { hovered = $0 }
                .actionCursor()
        }

        private var brandBody: some View {
            configuration.label
                .zoomFont(size: style.fontSize, weight: .medium)
                .foregroundStyle(AgentRelayBrandButtonTheme.foreground)
                .zoomPadding(.horizontal, style.horizontalPadding)
                .zoomFrame(maxWidth: style.expands ? .infinity : nil, minHeight: style.height)
                .background(isEnabled && hovered ? AgentRelayBrandButtonTheme.hover : AgentRelayBrandButtonTheme.background,
                            in: AgentRelayButtonShape())
                .overlay(AgentRelayButtonShape().stroke(AgentRelayBrandButtonTheme.border, lineWidth: 1.5).zoomPadding(0.75))
                .overlay(AgentRelayButtonShape().fill(.black.opacity(pressed ? 0.08 : 0)))
                .overlay(AgentRelayButtonShape().stroke(CloudTheme.ring,
                            lineWidth: isFocused && isEnabled ? 2 : 0).zoomPadding(-3))
                .opacity(isEnabled ? 1 : 0.5)
                .contentShape(AgentRelayButtonShape())
                .onHover { hovered = $0 }
                .actionCursor()
        }
    }
}
