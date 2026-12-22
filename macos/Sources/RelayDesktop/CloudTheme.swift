import AppKit
import SwiftUI

/// The desktop design's palette (relay-web `tools/design/desktop/spec`,
/// Part A §1.1). Tints the design gives as ink or blue at an alpha are
/// mixed here over the surface they sit on, so they stay opaque.
/// Dynamic NSColors preserve the existing Light / Dark / Match system setting.
/// Keep these paired with `LIGHT` and `DARK` in `gtk/src/ui/theme.rs`.
enum CloudTheme {
    /// The main content surface.
    static let background = color(0xffffff, 0x0f1b29)
    /// Ink: primary text and icons.
    static let foreground = color(0x20282e, 0xedf4fb)
    /// Cards and grouped rows: ink 3.5% over the main surface.
    static let card = color(0xf7f8f8, 0x172330)
    /// Zebra rows: ink 4% over the main surface.
    static let tableStripe = color(0xf6f6f7, 0x182431)
    /// Row hover: ink 5% over the main surface.
    static let tableHover = color(0xf4f4f5, 0x1a2633)
    /// Popovers, menus and dialogs.
    static let popover = color(0xffffff, 0x182a3e)
    /// The sidebar and title bar: the window material without its blur.
    static let sidebar = color(0xf6f9fc, 0x0a1520)
    /// Fields and secondary buttons: ink 5% over the main surface.
    static let muted = color(0xf4f4f5, 0x1a2633)
    /// Muted: secondary text. Light is darker than the design's #606b73,
    /// which reads at 5.1:1 on cards; settings text must reach 7:1.
    static let secondary = color(0x4a555c, 0xa8b8c8)
    /// Faint: tertiary text, column headers, labels and placeholders.
    static let placeholder = color(0x8d9ca7, 0x738394)
    /// Blue: the accent for focus, links, unread dots and send buttons.
    static let primary = color(0x4a90c2, 0x74b8e2)
    /// Selected rows: blue 11% (10% in dark) over the surface.
    static let hover = color(0xebf3f8, 0x192b3c)
    static let selectedText = color(0x161d22, 0xedf4fb)
    static let border = color(0x4a90c2, 0x74b8e2, lightAlpha: 0.16, darkAlpha: 0.16)
    /// The strong hairline: control outlines and key caps.
    static let input = color(0x4a90c2, 0x74b8e2, lightAlpha: 0.30, darkAlpha: 0.28)
    static let ring = color(0x4a90c2, 0x74b8e2)
    static let messageConnecting = color(0xb27a00, 0xe8a200)
    static let success = color(0x1d9f73, 0x63d18b)
    static let warning = Color(nsColor: warningColor)
    /// The amber for waiting and attention, also for AppKit drawing such as
    /// the menu bar icon. Light uses the darker text amber so it reads on white.
    static let warningColor = dynamic(0xb27a00, 0xe8a200)
    /// Deny and other destructive text (prototype 5a6f995: light #c2414a).
    static let danger = color(0xc2414a, 0xe5767d)
    /// A switch's "on" track.
    static let settingsAction = color(0x2f7bb0, 0x2f7bb0)
    /// Destructive text in Settings, held at 7:1 on the surface.
    static let settingsDanger = color(0x9b2335, 0xffa8b2)
    static let codeBackground = Color(nsColor: rgb(0x0d1723))
    static let codeForeground = Color(nsColor: rgb(0xdbe5f0))
    static let codeMuted = Color(nsColor: rgb(0x7c8a9b))
    /// Ink 8 %: hairlines and 1 px inner rings (Part B §0, `--v2-line`).
    static let hairline = color(0xedeeee, 0x212c3a)
    /// The Approval tag: blue text on blue 16 %.
    static let approvalFill = color(0xe2edf5, 0x1f3447)
    /// The Question tag and dot: purple text on purple 16 %.
    static let question = color(0x7a4fd0, 0xb893f9)
    static let questionFill = color(0xf0e8fe, 0x27294a)
    /// Deny and Denied: red 16 %, 24 % on hover.
    static let dangerFill = color(0xf9e5e6, 0x2f2532)
    static let dangerFillHover = color(0xf6d8da, 0x3f2a37)
    /// Approved and Answered: green 16 %.
    static let successFill = color(0xdbf0e9, 0x1c3839)
    /// Amber 12 % over the fill: the request card at the top of a session.
    static let warningFill = color(0xece6d8, 0x2f3129)

    static func previewBackground(dark: Bool) -> Color { Color(nsColor: rgb(dark ? 0x0f1b29 : 0xffffff)) }
    static func previewPanel(dark: Bool) -> Color { Color(nsColor: rgb(dark ? 0x1a2633 : 0xf4f4f5)) }
    static func previewBorder(dark: Bool) -> Color { Color(nsColor: rgb(dark ? 0x1f3447 : 0xe2edf5)) }

    private static func color(_ light: UInt32, _ dark: UInt32, lightAlpha: Double = 1, darkAlpha: Double = 1) -> Color {
        Color(nsColor: dynamic(light, dark, lightAlpha: lightAlpha, darkAlpha: darkAlpha))
    }

    private static func dynamic(_ light: UInt32, _ dark: UInt32, lightAlpha: Double = 1, darkAlpha: Double = 1) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
                ? rgb(dark, alpha: darkAlpha) : rgb(light, alpha: lightAlpha)
        }
    }

    private static func rgb(_ hex: UInt32, alpha: Double = 1) -> NSColor {
        NSColor(srgbRed: Double((hex >> 16) & 255) / 255,
                green: Double((hex >> 8) & 255) / 255,
                blue: Double(hex & 255) / 255, alpha: alpha)
    }
}

/// Native menu tracking provides arrow keys, type-ahead, Enter and Escape.
/// A pull-down opens below the field instead of nesting another speech bubble.
struct CloudSelect<Value: Hashable>: View {
    let title: String
    @Binding var selection: Value
    let options: [(Value, String)]

    var body: some View {
        CloudDropdown(title: title, selection: $selection, options: options)
            .frame(maxWidth: .infinity).zoomFrame(height: 28)
            .background(CloudTheme.background, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(CloudTheme.input).allowsHitTesting(false))
    }
}

struct CloudDropdown<Value: Hashable>: NSViewRepresentable {
    let title: String
    @Binding var selection: Value
    let options: [(Value, String)]

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> CloudDropdownButton {
        let button = CloudDropdownButton(frame: .zero, pullsDown: true)
        button.cell = CloudDropdownCell(textCell: "", pullsDown: true)
        button.isBordered = false
        button.preferredEdge = .minY
        button.autoenablesItems = false
        button.font = .systemFont(ofSize: 12)
        button.focusRingType = .exterior
        button.setContentHuggingPriority(.defaultLow, for: .horizontal)
        button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.target = context.coordinator
        button.action = #selector(Coordinator.choose(_:))
        return button
    }
    func updateNSView(_ button: CloudDropdownButton, context: Context) {
        context.coordinator.parent = self
        let size = context.environment.uiZoom.scale(12)
        if button.font?.pointSize != size { button.font = .systemFont(ofSize: size) }
        let labels = options.map(\.1)
        if Array(button.itemTitles.dropFirst()) != labels {
            button.removeAllItems()
            // AppKit reserves the first item as the pull-down's title.
            button.addItem(withTitle: "")
            button.addItems(withTitles: labels)
        }
        let index = options.firstIndex { $0.0 == selection } ?? 0
        button.selectItem(at: index + 1)
        button.item(at: 0)?.title = options.indices.contains(index) ? options[index].1 : title
        for (offset, item) in button.itemArray.enumerated() {
            item.state = offset == index + 1 ? .on : .off
        }
        button.setAccessibilityLabel(title)
        button.setAccessibilityValue(options.indices.contains(index) ? options[index].1 : title)
        button.menu?.minimumWidth = button.bounds.width
        button.needsLayout = true
    }
    final class Coordinator: NSObject {
        var parent: CloudDropdown
        init(_ parent: CloudDropdown) { self.parent = parent }
        @objc func choose(_ sender: NSPopUpButton) {
            let index = sender.indexOfSelectedItem - 1
            guard parent.options.indices.contains(index) else { return }
            parent.selection = parent.options[index].0
        }
    }
}

private final class CloudDropdownCell: NSPopUpButtonCell {
    override func titleRect(forBounds rect: NSRect) -> NSRect {
        let frame = super.titleRect(forBounds: rect)
        return NSRect(x: frame.minX + 8, y: frame.minY, width: max(0, frame.width - 8), height: frame.height)
    }
}

final class CloudDropdownButton: NSPopUpButton {
    override var alignmentRectInsets: NSEdgeInsets { NSEdgeInsetsZero }

    override func layout() {
        super.layout()
        menu?.minimumWidth = bounds.width
    }
    override func resetCursorRects() {
        super.resetCursorRects()
        addCursorRect(bounds, cursor: .pointingHand)
    }
}

struct CloudControlStyle: ButtonStyle {
    var flat = false
    var height: CGFloat = 28
    var horizontalPadding: CGFloat = 10
    func makeBody(configuration: Configuration) -> some View {
        Control(configuration: configuration, flat: flat, height: height, horizontalPadding: horizontalPadding)
    }
    private struct Control: View {
        let configuration: Configuration
        let flat: Bool
        let height: CGFloat
        let horizontalPadding: CGFloat
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovered = false
        var body: some View {
            configuration.label.zoomFont(size: 12)
                .foregroundStyle(configuration.role == .destructive ? CloudTheme.settingsDanger : CloudTheme.foreground)
                .zoomPadding(.horizontal, horizontalPadding).zoomFrame(height: height)
                .background(isEnabled && (hovered || configuration.isPressed) ? CloudTheme.hover : flat ? .clear : CloudTheme.background,
                            in: RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(flat ? .clear : CloudTheme.input))
                .contentShape(Rectangle()).onHover { hovered = $0 }
                .opacity(isEnabled ? 1 : 0.45)
                .actionCursor()
        }
    }
}

struct CloudMenuOption: View {
    let title: String
    let selected: Bool
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Text(title).frame(maxWidth: .infinity, alignment: .leading)
                Image(systemName: "checkmark").opacity(selected ? 1 : 0)
            }
        }.buttonStyle(CloudControlStyle(flat: true))
            .accessibilityValue(selected ? "Selected" : "Not selected")
    }
}

/// Reassert the cursor as the pointer moves: hosting views can replace cursor rectangles.
/// Do not push onto NSCursor's global stack; nested controls and disappearing rows
/// must not leave a stale hand cursor behind.
struct ActionCursor: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    @State private var pointer = ActionCursorState()

    func body(content: Content) -> some View {
        content
            .onContinuousHover { phase in
                switch phase {
                case .active: pointer.enter(enabled: isEnabled)
                case .ended: pointer.leave()
                }
            }
            .onChange(of: isEnabled) { pointer.enabledChanged($1) }
            .onDisappear { pointer.leave() }
    }
}

/// Cursor ownership lasts only while the pointer is over this control.
struct ActionCursorState {
    private var hovering = false

    mutating func enter(enabled: Bool) {
        hovering = true
        (enabled ? NSCursor.pointingHand : NSCursor.arrow).set()
    }

    func enabledChanged(_ enabled: Bool) {
        if hovering { (enabled ? NSCursor.pointingHand : NSCursor.arrow).set() }
    }

    mutating func leave() {
        guard hovering else { return }
        hovering = false
        NSCursor.arrow.set()
    }
}

extension View {
    func actionCursor() -> some View { modifier(ActionCursor()) }
}

/// Preserve native button rendering and keyboard behavior while adding hover
/// feedback and the same cursor as our custom controls.
struct NativeActionButtonStyle<Base: PrimitiveButtonStyle>: PrimitiveButtonStyle {
    let base: Base

    func makeBody(configuration: Configuration) -> some View {
        base.makeBody(configuration: configuration).modifier(NativeActionHover())
    }

    private struct NativeActionHover: ViewModifier {
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovered = false

        func body(content: Content) -> some View {
            content
                .overlay(RoundedRectangle(cornerRadius: 5)
                    .strokeBorder(CloudTheme.ring.opacity(hovered && isEnabled ? 0.6 : 0))
                    .allowsHitTesting(false))
                .onHover { hovered = $0 }
                .actionCursor()
        }
    }
}
