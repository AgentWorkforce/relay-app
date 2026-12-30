import SwiftUI
import RelayDesktopCore

struct SessionColumnSettings: View {
    @Binding var layout: SessionColumnLayout
    @Binding var grouping: LocalSessionGrouping
    @Binding var showHidden: Bool
    var sort: Binding<LocalSessionSort> = .constant(LocalSessionSort())
    var showFinished: Binding<Bool> = .constant(true)
    var showDetails: Binding<Bool> = .constant(false)
    var sortColumns: [LocalSessionSortColumn] = LocalSessionSortColumn.allCases
    @State private var isPresented = false
    @State private var window: NSWindow?
    var body: some View {
        Button { isPresented.toggle() } label: {
            Image(systemName: "rectangle.split.3x1")
                .zoomFont(size: 16)
                .zoomFrame(width: 32, height: 32)
                .accessibilityHidden(true)
        }
            .buttonStyle(NavButtonStyle(kind: .icon))
            .help("View options").accessibilityLabel("View options")
            .background(WindowReader { window = $0 })
            .popover(isPresented: $isPresented) {
                SessionColumnEditor(layout: $layout, grouping: $grouping, showHidden: $showHidden,
                                    sort: sort, showFinished: showFinished, showDetails: showDetails,
                                    sortColumns: sortColumns, close: { isPresented = false }, resetWindow: {
                    guard let window, !window.styleMask.contains(.fullScreen) else { return }
                    let size = SessionColumnLayout.defaultWindowSize
                    let available = window.screen?.visibleFrame.size ?? size
                    let chrome = window.frameRect(forContentRect: NSRect(origin: .zero, size: size)).height - size.height
                    window.setContentSize(NSSize(width: min(size.width, available.width), height: min(size.height, available.height - chrome)))
                })
            }
    }
}

struct SessionColumnEditor: View {
    @Binding var layout: SessionColumnLayout
    @Binding var grouping: LocalSessionGrouping
    @Binding var showHidden: Bool
    var sort: Binding<LocalSessionSort> = .constant(LocalSessionSort())
    var showFinished: Binding<Bool> = .constant(true)
    var showDetails: Binding<Bool> = .constant(false)
    var sortColumns: [LocalSessionSortColumn] = LocalSessionSortColumn.allCases
    let close: () -> Void
    var resetWindow: () -> Void = {}
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var cancelled = false
    @State private var dragging: SessionColumn?
    @GestureState private var gesture: DragGesture.Value?
    private let rowHeight: CGFloat = 40
    private let rowSpacing: CGFloat = 6

    private var sourceIndex: Int? { dragging.flatMap { layout.order.firstIndex(of: $0) } }
    private var targetIndex: Int? {
        guard let sourceIndex, let gesture else { return nil }
        return destination(from: sourceIndex, translation: gesture.translation.height)
    }
    private func destination(from index: Int, translation: CGFloat) -> Int {
        min(layout.order.count - 1, max(0, index + Int((translation / (rowHeight + rowSpacing)).rounded())))
    }
    private func offset(at index: Int) -> CGFloat {
        guard let sourceIndex, let targetIndex, let gesture else { return 0 }
        let step = rowHeight + rowSpacing
        if index == sourceIndex {
            return min(CGFloat(layout.order.count - 1 - index) * step, max(-CGFloat(index) * step, gesture.translation.height))
        }
        if index > sourceIndex && index <= targetIndex { return -step }
        if index < sourceIndex && index >= targetIndex { return step }
        return 0
    }
    private var movement: Animation? { reduceMotion ? nil : .interactiveSpring(response: 0.25, dampingFraction: 0.86) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Group by").zoomFont(.caption, weight: .medium)
                CloudSelect(title: "Group by", selection: $grouping,
                            options: LocalSessionGrouping.allCases.map { ($0, $0.rawValue) })
                    .accessibilityLabel("Group sessions")
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("Sort by").zoomFont(.caption, weight: .medium)
                HStack(spacing: 8) {
                    CloudSelect(title: "Sort by", selection: Binding(
                        get: { sort.wrappedValue.column },
                        set: { sort.wrappedValue = LocalSessionSort(column: $0) }),
                        options: sortColumns.map { ($0, $0.rawValue) })
                        .accessibilityLabel("Sort sessions")
                    let ascending = sort.wrappedValue.ascending
                    Button { sort.wrappedValue = LocalSessionSort(column: sort.wrappedValue.column, ascending: !ascending) } label: {
                        Image(systemName: ascending ? "arrow.up" : "arrow.down").zoomFrame(width: 28, height: 28)
                    }
                    .help(ascending ? "Ascending. Click to sort descending" : "Descending. Click to sort ascending")
                    .accessibilityLabel("Sort direction").accessibilityValue(ascending ? "Ascending" : "Descending")
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("Show").zoomFont(.caption, weight: .medium)
                Toggle("Finished sessions", isOn: showFinished).toggleStyle(.checkbox)
                Toggle("Hidden sessions", isOn: $showHidden).toggleStyle(.checkbox)
                Toggle("Detail pane", isOn: showDetails).toggleStyle(.checkbox)
            }
            VStack(alignment: .leading, spacing: 10) {
                Text("\(layout.visible.count) of \(layout.order.count) columns shown").zoomFont(.caption)
                VStack(spacing: rowSpacing) {
                    ForEach(Array(layout.order.enumerated()), id: \.element) { index, column in
                        columnRow(column, index: index)
                            .offset(y: offset(at: index))
                            .zIndex(dragging == column && gesture != nil ? 1 : 0)
                            .animation(dragging == column ? nil : movement, value: targetIndex)
                    }
                }
                .background(alignment: .top) {
                    if let targetIndex {
                        RoundedRectangle(cornerRadius: 8)
                            .fill(CloudTheme.primary.opacity(0.06))
                            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(CloudTheme.primary.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
                            .zoomFrame(height: rowHeight)
                            .offset(y: CGFloat(targetIndex) * (rowHeight + rowSpacing))
                    }
                }
                .coordinateSpace(name: "column-order")
            }
            HStack {
                Button("Reset to default") { dragging = nil; withAnimation(movement) { layout = SessionColumnLayout() }; resetWindow() }
                Spacer()
                Button("Done", action: close)
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 32))
                    .keyboardShortcut(.defaultAction)
            }
        }.zoomPadding(20).zoomFrame(width: 380)
            .onExitCommand { if dragging != nil { cancelled = true; dragging = nil } else { close() } }
            .onChange(of: gesture == nil) { _, ended in if ended { dragging = nil; cancelled = false } }
            .onDisappear { dragging = nil }
    }

    private func columnRow(_ column: SessionColumn, index: Int) -> some View {
        let lifted = dragging == column && gesture != nil
        return HStack(spacing: 8) {
            Image(systemName: "line.3.horizontal")
                .foregroundStyle(CloudTheme.secondary)
                .zoomFrame(width: 28, height: rowHeight)
                .contentShape(Rectangle()).help("Drag to reorder \(column.title)")
                .accessibilityLabel("Reorder \(column.title)")
                .gesture(DragGesture(minimumDistance: 4, coordinateSpace: .named("column-order"))
                    .updating($gesture) { value, state, _ in state = value }
                    .onChanged { _ in if dragging == nil && !cancelled { dragging = column } }
                    .onEnded { value in
                        guard dragging == column else { return }
                        let target = destination(from: index, translation: value.translation.height)
                        withAnimation(movement) {
                            layout.move(column, to: layout.order[target])
                            dragging = nil
                        }
                    })
            Toggle(column.title, isOn: Binding(get: { !layout.hidden.contains(column) }, set: { layout.setVisible($0, for: column) }))
                .toggleStyle(.checkbox).lineLimit(1)
                .disabled(layout.visible.count == 1 && !layout.hidden.contains(column))
                .accessibilityLabel("Show \(column.title)")
            Spacer(minLength: 0)
            Button { withAnimation(movement) { layout.move(column, to: layout.order[index - 1]) } } label: { Image(systemName: "arrow.up").zoomFrame(width: 16) }
                .disabled(index == 0).help("Move \(column.title) up").accessibilityLabel("Move \(column.title) up")
            Button { withAnimation(movement) { layout.move(column, to: layout.order[index + 1]) } } label: { Image(systemName: "arrow.down").zoomFrame(width: 16) }
                .disabled(index == layout.order.count - 1).help("Move \(column.title) down").accessibilityLabel("Move \(column.title) down")
        }
        .zoomPadding(.horizontal, 8).zoomFrame(height: rowHeight)
        .background(lifted ? CloudTheme.card : CloudTheme.muted, in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(lifted ? CloudTheme.primary : .clear, lineWidth: 1))
        .shadow(color: .black.opacity(lifted ? 0.18 : 0), radius: 8, y: 4)
    }
}
