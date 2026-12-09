import SwiftUI
import AppKit
import RelayDesktopCore

/// A hairline separator with a wider hit area and equivalent keyboard controls.
struct SessionDetailsResizeHandle: View {
    @Binding var width: Double
    @Environment(\.uiZoom) private var zoom
    @State private var dragStart: Double?
    @State private var hovered = false
    @FocusState private var focused: Bool

    var body: some View {
        Rectangle().fill(hovered || focused || dragStart != nil ? CloudTheme.ring : CloudTheme.border)
            .frame(width: hovered || focused ? 2 : 1)
            .frame(width: 7).contentShape(Rectangle())
            .onHover { hovered = $0 }
            .gesture(DragGesture(minimumDistance: 0).onChanged { value in
                if dragStart == nil { dragStart = width }
                width = SessionDetailsLayout.resizedWidth((dragStart ?? width) + Double(value.translation.width / zoom.factor))
            }.onEnded { _ in dragStart = nil })
            .simultaneousGesture(TapGesture(count: 2).onEnded { width = SessionDetailsLayout.defaultWidth })
            .focusable().focused($focused)
            .onKeyPress(keys: [.leftArrow, .rightArrow], phases: [.down, .repeat]) { key in
                width = SessionDetailsLayout.keyboardWidth(width, right: key.key == .rightArrow,
                    largeStep: key.modifiers.contains(.shift))
                return .handled
            }
            .accessibilityLabel("Resize session details")
            .accessibilityValue("\(Int(SessionDetailsLayout.restoredWidth(width))) points")
            .accessibilityAdjustableAction { direction in
                width = SessionDetailsLayout.resizedWidth(width + (direction == .increment ? 16 : -16))
            }
            .accessibilityHint("Use Left or Right Arrow to resize, Shift for larger steps. Double-click to reset.")
            .onContinuousHover { phase in
                switch phase {
                case .active: NSCursor.resizeLeftRight.set()
                case .ended: NSCursor.arrow.set()
                }
            }
    }
}

/// The prototype's ink/surface primary action in the compact details row.
/// Other session-opening surfaces retain their established control style.
struct SessionOpenActionStyle: ButtonStyle {
    var height: CGFloat

    @ViewBuilder func makeBody(configuration: Configuration) -> some View {
        if height == 32 {
            CompactAction(configuration: configuration)
        } else {
            CloudControlStyle(height: height, horizontalPadding: 12).makeBody(configuration: configuration)
        }
    }

    private struct CompactAction: View {
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled
        @Environment(\.isFocused) private var focused
        @State private var hovered = false

        var body: some View {
            configuration.label.zoomFont(size: 13, weight: .medium)
                .foregroundStyle(CloudTheme.background)
                .zoomPadding(.horizontal, 14).zoomFrame(minHeight: 32)
                .background(CloudTheme.foreground, in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.ring, lineWidth: focused ? 2 : 0))
                .opacity(enabled ? (configuration.isPressed ? 0.75 : (hovered ? 0.9 : 1)) : 0.4)
                .contentShape(RoundedRectangle(cornerRadius: 8)).onHover { hovered = $0 }.actionCursor()
        }
    }
}
