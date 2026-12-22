import RelayDesktopCore
import SwiftUI

/// Filter beside the search (spec Part A §3.3): each entry toggles its tag
/// in the search, and a badge counts the ones on.
struct SessionFilterMenu: View {
    @Environment(AppModel.self) private var model
    @State private var open = false

    var body: some View {
        let count = SessionQuickFilter.selectedCount(in: model.sessionSearch)
        Button { open.toggle() } label: {
            HStack(spacing: 6) {
                Label(SessionQuickFilter.menuTitle, systemImage: "line.3.horizontal.decrease")
                    .zoomFont(size: 14, weight: .regular)
                if count > 0 {
                    Text("\(count)").zoomFont(size: 11, weight: .medium).monospacedDigit()
                        .foregroundStyle(.white)
                        .zoomFrame(minWidth: 16, minHeight: 16)
                        .background(CloudTheme.settingsAction, in: Capsule())
                }
            }
        }
        .buttonStyle(SessionDisplayButtonStyle(flat: true, on: open))
        .accessibilityValue(count > 0 ? "\(count) on" : "")
        .popover(isPresented: $open, arrowEdge: .bottom) {
            VStack(spacing: 0) {
                ForEach(SessionQuickFilter.all) { filter in row(filter) }
            }
            .zoomPadding(4)
            .zoomFrame(width: 220)
        }
    }

    private func row(_ filter: SessionQuickFilter) -> some View {
        let on = LocalSessionQuery(model.sessionSearch).containsSelection(filter.field, value: filter.value)
        return Button {
            model.sessionSearch = LocalSessionQuery.suggesting(model.sessionSearch, field: filter.field, value: filter.value)
        } label: {
            HStack(spacing: 9) {
                marker(filter).zoomFrame(width: 16)
                Text(filter.title).zoomFont(size: 13)
                Spacer(minLength: 16)
                Image(systemName: "checkmark").zoomFont(size: 12, weight: .medium).opacity(on ? 1 : 0)
            }
            .zoomPadding(.horizontal, 10).zoomFrame(height: 31)
            .contentShape(Rectangle())
        }
        .buttonStyle(SessionFilterRowStyle())
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    @ViewBuilder private func marker(_ filter: SessionQuickFilter) -> some View {
        switch filter.value {
        case "active": Circle().fill(CloudTheme.success).zoomFrame(width: 7, height: 7)
        case "on-relay": Image(systemName: "antenna.radiowaves.left.and.right").zoomFont(size: 12)
        default: Image(systemName: "desktopcomputer").zoomFont(size: 12)
        }
    }
}

/// A menu row (spec §3.9): muted text that inks and fills on hover.
struct SessionFilterRowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Row(configuration: configuration) }
    private struct Row: View {
        let configuration: Configuration
        @State private var hovered = false
        var body: some View {
            configuration.label
                .foregroundStyle(hovered || configuration.isPressed ? CloudTheme.foreground : CloudTheme.secondary)
                .background(hovered || configuration.isPressed ? CloudTheme.hover : .clear, in: RoundedRectangle(cornerRadius: 8))
                .onHover { hovered = $0 }
        }
    }
}
