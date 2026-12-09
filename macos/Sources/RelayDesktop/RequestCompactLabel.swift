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
            Text(Self.timestamp(entry.startedAtMs))
                .zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.secondary)
                .lineLimit(1).fixedSize(horizontal: true, vertical: false)
            Text(entry.status.map(String.init) ?? (entry.durationMs == nil ? "Pending" : entry.failed ? "Failed" : "Completed"))
                .zoomFont(size: 12).foregroundStyle(entry.failed ? CloudTheme.settingsDanger : CloudTheme.secondary)
                .lineLimit(1).zoomFrame(minWidth: 52, alignment: .leading)
                .fixedSize(horizontal: true, vertical: false)
            Text(entry.durationMs.map { "\($0) ms" } ?? "—")
                .zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.secondary)
                .lineLimit(1).zoomFrame(width: 64, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }

    /// The prototype's compact clock uses HH:mm:ss, without a wrapping day period.
    /// The cached default follows zone changes and is never mutated by test overrides.
    private static let currentClock = makeClock(timeZone: .autoupdatingCurrent)

    private static func makeClock(timeZone: TimeZone) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = "HH:mm:ss"
        return formatter
    }

    static func timestamp(_ milliseconds: Int, timeZone: TimeZone? = nil) -> String {
        let formatter = timeZone.map { makeClock(timeZone: $0) } ?? currentClock
        return formatter.string(from: Date(timeIntervalSince1970: Double(milliseconds) / 1000))
    }
}
