import Foundation

public enum SessionColumn: String, CaseIterable, Identifiable {
    case session, machine, status, updated, relay, upload, project, harness, directory, sessionID, model, reasoning, created
    public var id: String { rawValue }
    public var title: String {
        switch self {
        case .session: return "Session"
        case .machine: return "Machine"
        case .project: return "Project"
        case .updated: return "Updated"
        case .relay: return "Messages"
        case .upload: return "Upload"
        case .harness: return "Agent tool"
        case .directory: return "Directory"
        case .sessionID: return "Session ID"
        case .status: return "Status"
        case .model: return "Model"
        case .reasoning: return "Reasoning"
        case .created: return "Created"
        }
    }
    public var width: CGFloat {
        switch self {
        case .session: return 260
        case .project: return 160
        case .machine: return 112
        case .harness: return 140
        case .updated: return 72
        case .relay: return 64
        case .upload: return 104
        case .directory, .sessionID: return 220
        case .status: return 88
        case .reasoning: return 130
        case .model, .created: return 200
        }
    }
    public var minimumWidth: CGFloat { self == .session ? 120 : self == .relay ? 56 : 80 }
    public var defaultVisible: Bool { Self.allCases.firstIndex(of: self)! < 6 }
    public var sortColumn: LocalSessionSortColumn? {
        switch self {
        case .session: return .session
        case .machine: return nil
        case .project: return .project
        case .updated: return .updated
        case .relay: return .relay
        case .upload: return .upload
        case .harness: return .harness
        case .model: return .model
        case .reasoning: return .reasoning
        case .status: return .status
        case .created: return .created
        case .directory: return .directory
        case .sessionID: return .sessionID
        }
    }
}

/// Local presentation only: hiding a control never changes the session's state.
public struct SessionColumnLayout: Equatable {
    public static let preferenceKey = "sessionColumns.v1"
    public private(set) var order = SessionColumn.allCases
    public private(set) var hidden = Set(SessionColumn.allCases.filter { !$0.defaultVisible })
    public private(set) var widths: [SessionColumn: CGFloat] = [:]
    public private(set) var hidesUploadLabel = false
    public var visible: [SessionColumn] { order.filter { !hidden.contains($0) } }
    /// Give long session titles spare space, even after columns are reordered.
    public var expandingColumn: SessionColumn? { visible.contains(.session) ? .session : visible.last }
    public static let defaultWindowSize = CGSize(width: 1280, height: 800)
    public var minimumWidth: CGFloat { visible.reduce(64) { $0 + width(for: $1) } + CGFloat(visible.count) * 12 }
    public init(data: Data? = nil) {
        guard let data, let entries = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]] else { return }
        var seen: [SessionColumn] = []
        for entry in entries {
            guard let id = entry["id"] as? String, let column = SessionColumn(rawValue: id), !seen.contains(column) else { continue }
            seen.append(column)
            if let width = entry["width"] as? Double { setWidth(CGFloat(width), for: column) }
            if (entry["visible"] as? Bool) ?? column.defaultVisible { hidden.remove(column) }
            else { hidden.insert(column) }
        }
        order = seen + order.filter { !seen.contains($0) }
        if visible.isEmpty { hidden.remove(order[0]) }
    }
    public var data: Data {
        (try? JSONSerialization.data(withJSONObject: order.map { column -> [String: Any] in
            var entry: [String: Any] = ["id": column.rawValue, "visible": !hidden.contains(column)]
            if let width = widths[column] { entry["width"] = Double(width) }
            return entry
        })) ?? Data()
    }
    public func width(for column: SessionColumn) -> CGFloat { widths[column] ?? column.width }
    /// Match the prototype's compact table without saving responsive changes
    /// over the person's Display choices or column widths.
    public func presented(in availableWidth: CGFloat) -> Self {
        guard availableWidth.isFinite, availableWidth > 0 else { return self }
        guard availableWidth <= 760 || availableWidth < minimumWidth else { return self }
        var result = self
        if availableWidth <= 760 { result.applyCompactColumns() }
        result.hideColumnsToFit(availableWidth, optionalOnly: true)
        if result.minimumFittedWidth > availableWidth && !result.hidesUploadLabel {
            result.applyCompactColumns()
        }
        result.hideColumnsToFit(availableWidth, optionalOnly: false)
        if let expanding = result.expandingColumn {
            let fixed = result.visible.filter { $0 != expanding }.reduce(CGFloat(64 + result.visible.count * 12)) { $0 + result.width(for: $1) }
            result.widths[expanding] = max(expanding.minimumWidth, availableWidth - fixed)
        }
        return result
    }

    private static let coreColumns: Set<SessionColumn> = [.session, .status, .updated, .relay, .upload]

    private var minimumFittedWidth: CGFloat {
        visible.reduce(CGFloat(64 + visible.count * 12)) { total, column in
            total + (column == expandingColumn ? column.minimumWidth : width(for: column))
        }
    }

    private mutating func applyCompactColumns() {
        let retained = visible.filter { Self.coreColumns.contains($0) }
        let kept = retained.isEmpty ? Array(visible.prefix(1)) : retained
        hidden.formUnion(visible.filter { !kept.contains($0) })
        hidesUploadLabel = true
        for column in kept { widths[column] = column == .upload ? 24 : column.width }
    }

    private mutating func hideColumnsToFit(_ width: CGFloat, optionalOnly: Bool) {
        let expanding = expandingColumn
        for column in visible.reversed() where column != expanding {
            guard minimumFittedWidth > width else { break }
            if !optionalOnly || !Self.coreColumns.contains(column) { hidden.insert(column) }
        }
    }
    public mutating func setWidth(_ width: CGFloat, for column: SessionColumn) {
        guard width.isFinite else { return }
        widths[column] = min(1200, max(column.minimumWidth, width.rounded()))
    }
    public mutating func setVisible(_ visible: Bool, for column: SessionColumn) {
        if visible { hidden.remove(column) }
        else if self.visible.count > 1 { hidden.insert(column) }
    }
    public mutating func move(_ column: SessionColumn, to target: SessionColumn) {
        guard let from = order.firstIndex(of: column), let to = order.firstIndex(of: target), from != to else { return }
        order.remove(at: from)
        order.insert(column, at: to)
    }
}
