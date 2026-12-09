import RelayDesktopCore
import SwiftUI

/// The prototype's Display popover: two rows and wrapping column chips.
struct SessionDisplayOptions: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    let availableWidth: CGFloat
    private let columns: [SessionColumn] = [.harness, .model, .directory, .machine, .created]
    private var changed: Bool {
        model.sessionGrouping != .thread || model.sessionColumns != SessionColumnLayout() || model.showHiddenSessions
    }

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Text("Grouping").foregroundStyle(CloudTheme.secondary)
                Spacer(minLength: 0)
                Menu {
                    ForEach([LocalSessionGrouping.thread, .none, .harness, .project, .status, .machine, .week]) { group in
                        Button { model.sessionGrouping = group } label: {
                            if group == model.sessionGrouping { Label(group.title, systemImage: "checkmark") }
                            else { Text(group.title) }
                        }
                    }
                } label: {
                    HStack(spacing: 8) {
                        Text(model.sessionGrouping.title)
                        Image(systemName: "chevron.down").zoomFont(size: 9).foregroundStyle(CloudTheme.secondary)
                    }.zoomPadding(.horizontal, 8).zoomFrame(height: 26)
                        .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 6))
                }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            }.zoomFrame(height: 36)
            HStack {
                Text("Show hidden sessions").foregroundStyle(CloudTheme.secondary)
                Spacer(minLength: 0)
                Toggle("Show hidden sessions", isOn: $model.showHiddenSessions)
                    .labelsHidden().toggleStyle(SessionTableSwitchStyle())
            }.zoomFrame(height: 36)
            Divider().overlay(CloudTheme.border).zoomPadding(.top, 4)
            VStack(alignment: .leading, spacing: 8) {
                Text("Columns").foregroundStyle(CloudTheme.secondary)
                DisplayChipFlow(spacing: zoom.scale(6)) {
                    ForEach(columns) { column in
                        let active = model.sessionColumns.visible.contains(column)
                        Button { model.sessionColumns.setVisible(!active, for: column) } label: {
                            Text(column.title).zoomFont(size: 12, weight: .regular)
                                .foregroundStyle(active ? CloudTheme.foreground : CloudTheme.secondary)
                                .zoomPadding(.horizontal, 7).zoomFrame(height: 22)
                                .background(active ? CloudTheme.card : Color.clear, in: RoundedRectangle(cornerRadius: 6))
                                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(CloudTheme.border, lineWidth: 1))
                        }.buttonStyle(.plain).accessibilityValue(active ? "Shown" : "Hidden")
                    }
                }
                if model.sessionColumns.visible.contains(where: { !model.sessionColumns.presented(in: availableWidth).visible.contains($0) }) {
                    Text("Some columns are hidden until the window is wider.")
                        .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }.zoomPadding(.top, 10).zoomPadding(.bottom, 12)
            Divider().overlay(CloudTheme.border)
            HStack {
                Spacer()
                Button("Reset display") {
                    model.sessionGrouping = .thread
                    model.sessionColumns = SessionColumnLayout()
                    model.showHiddenSessions = false
                }.buttonStyle(.plain).disabled(!changed).foregroundStyle(CloudTheme.secondary)
            }.zoomFont(size: 12).zoomPadding(.top, 8).zoomPadding(.bottom, 6)
        }.zoomFont(size: 13, weight: .regular).zoomPadding(.horizontal, 12).zoomPadding(.vertical, 6).zoomFrame(width: 280)
    }
}

private struct DisplayChipFlow: Layout {
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let placements = positions(subviews, width: proposal.width ?? .infinity)
        return CGSize(width: proposal.width ?? placements.map { $0.rect.maxX }.max() ?? 0,
                      height: placements.map { $0.rect.maxY }.max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for placement in positions(subviews, width: bounds.width) {
            subviews[placement.index].place(at: CGPoint(x: bounds.minX + placement.rect.minX, y: bounds.minY + placement.rect.minY),
                                           anchor: .topLeading, proposal: ProposedViewSize(placement.rect.size))
        }
    }

    private func positions(_ subviews: Subviews, width: CGFloat) -> [(index: Int, rect: CGRect)] {
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0
        return subviews.enumerated().map { index, view in
            let size = view.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            let rect = CGRect(origin: CGPoint(x: x, y: y), size: size)
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
            return (index, rect)
        }
    }
}
