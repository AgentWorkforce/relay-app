import RelayDesktopCore
import SwiftUI

/// The request list shares the prototype's single-line columns; full evidence
/// remains in the disclosure and clipboard report.
struct RequestCompactLabel: View {
    let entry: RequestEntry

    var body: some View {
        HStack(spacing: 12) {
            Circle().fill(entry.failed ? CloudTheme.settingsDanger : entry.durationMs == nil ? CloudTheme.secondary : CloudTheme.success)
                .zoomFrame(width: 6, height: 6).accessibilityHidden(true)
            Text("\(entry.method) \(entry.endpoint)")
                .zoomFont(size: 12, design: .monospaced).lineLimit(1).truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
                .help("\(entry.serviceName) · \(entry.method) \(entry.endpoint)")
            Text(entry.status.map(String.init) ?? (entry.durationMs == nil ? "Pending" : entry.failed ? "Failed" : "Completed"))
                .zoomFont(size: 12).foregroundStyle(entry.failed ? CloudTheme.settingsDanger : CloudTheme.secondary)
            Text(entry.durationMs.map { "\($0) ms" } ?? "—")
                .zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.secondary)
                .zoomFrame(width: 52, alignment: .trailing)
            Text(Date(timeIntervalSince1970: Double(entry.startedAtMs) / 1000).formatted(date: .omitted, time: .standard))
                .zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.secondary)
                .zoomFrame(width: 64, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }
}
