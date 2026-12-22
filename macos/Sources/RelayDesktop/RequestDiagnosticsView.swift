import RelayDesktopCore
import SwiftUI

struct RequestDiagnosticsView: View {
    @Environment(AppModel.self) private var model
    @State private var failuresOnly = false
    @State private var expanded: Set<String> = []
    @State private var copiedProblems = false

    private var entries: [RequestEntry] {
        var entries = model.requestEntries
        if let selected = model.selectedRequest, !entries.contains(where: { $0.id == selected.id }) {
            entries.insert(selected, at: 0)
        }
        return entries.filter { !failuresOnly || $0.failed }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !model.appStatusProblems.isEmpty {
                Text("Current problems").zoomFont(.headline).foregroundStyle(CloudTheme.warning).id("app-problems")
                ForEach(model.appStatusProblems, id: \.self) { problem in
                    Text(problem).textSelection(.enabled)
                }
                Button(copiedProblems ? "Copied" : "Copy details") {
                    copiedProblems = RelayClipboard.copy(model.appStatusProblems.joined(separator: "\n\n"))
                }
                .task(id: copiedProblems) {
                    guard copiedProblems else { return }
                    try? await Task.sleep(for: .seconds(2))
                    copiedProblems = false
                }
                Divider()
            }
            HStack(spacing: 10) {
                Text(DiagnosticsPageCopy.requests).zoomFont(size: 14, weight: .medium)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                Text(DiagnosticsPageCopy.failuresOnly).zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
                    .accessibilityHidden(true)
                Toggle(DiagnosticsPageCopy.failuresOnly, isOn: $failuresOnly)
                    .labelsHidden()
                    .toggleStyle(SessionTableSwitchStyle())
                    .actionCursor()
            }
            if let error = model.requestLogError {
                Text(error).zoomFont(.caption).foregroundStyle(CloudTheme.warning)
            }
            if entries.isEmpty {
                Text(failuresOnly ? "No failed requests." : "No requests recorded yet.")
                    .foregroundStyle(CloudTheme.secondary).zoomPadding(.vertical, 16)
            }
            VStack(spacing: 0) {
            ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
                if index > 0 { SettingsDivider() }
                DisclosureGroup(isExpanded: Binding(
                    get: { expanded.contains(entry.id) || model.selectedRequest?.id == entry.id },
                    set: { value in
                        if value { expanded.insert(entry.id) }
                        else {
                            expanded.remove(entry.id)
                            if model.selectedRequest?.id == entry.id { model.selectedRequest = nil }
                        }
                    }
                )) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(entry.endpoint).textSelection(.enabled)
                        Text("Request").fontWeight(.medium)
                        Text(entry.request).textSelection(.enabled)
                        Text("Response").fontWeight(.medium)
                        Text(entry.response).textSelection(.enabled)
                        Button("Copy request details") {
                            RelayClipboard.copy("\(entry.serviceName) · \(entry.method) \(entry.endpoint)\nStatus: \(entry.status.map(String.init) ?? "Unavailable") · \(entry.durationMs.map { "\($0) ms" } ?? "Pending")\nRequest\n\(entry.request)\nResponse\n\(entry.response)")
                        }
                    }
                    .zoomFont(size: 11, design: .monospaced)
                    .frame(maxWidth: .infinity, alignment: .leading).zoomPadding(.top, 8)
                } label: {
                    RequestCompactLabel(entry: entry)
                }
                .disclosureGroupStyle(RequestDisclosureStyle())
                .background(model.selectedRequest?.id == entry.id ? CloudTheme.warning.opacity(0.10) : .clear)
                .id(entry.id)
            }
            }.background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 12))
        }
        .onChange(of: model.selectedRequest?.id) { failuresOnly = false }
    }
}

private struct RequestDisclosureStyle: DisclosureGroupStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                configuration.isExpanded.toggle()
            } label: {
                HStack(spacing: 8) {
                    configuration.label
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 8).zoomFrame(minHeight: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(configuration.isExpanded ? "Expanded" : "Collapsed")
            if configuration.isExpanded {
                configuration.content
                    .zoomPadding(.horizontal, 12).zoomPadding(.bottom, 12)
            }
        }
    }
}
