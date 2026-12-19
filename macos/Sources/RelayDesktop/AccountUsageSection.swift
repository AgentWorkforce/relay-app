import RelayDesktopCore
import SwiftUI

// MARK: - Account usage

/// Each Claude Code folder's or Codex home's subscription usage
/// (`accounts.usage`), one row per account, read when the page opens and
/// again on Refresh.
struct AccountUsageSection: View {
    let provider: String
    @Environment(AppModel.self) private var model
    @State private var usage: AccountsUsage?
    @State private var reading = false

    var body: some View {
        let accounts = AccountUsageCopy.accounts(usage, provider: provider)
        SettingsSection(title: AccountUsageCopy.sectionTitle, description: AccountUsageCopy.detail) {
            VStack(spacing: 0) {
                if usage == nil {
                    Text(AccountUsageCopy.reading)
                        .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .zoomPadding(16)
                }
                ForEach(Array(accounts.enumerated()), id: \.element.path) { index, account in
                    if index > 0 { SettingsDivider() }
                    HStack(alignment: .top, spacing: 14) {
                        SettingsIcon(systemImage: "gauge.with.dots.needle.33percent")
                        VStack(alignment: .leading, spacing: 2) {
                            Text(ClaudeFolders.displayPath(account.path, home: NSHomeDirectory()))
                                .zoomFont(.body, weight: .medium)
                                .lineLimit(1).truncationMode(.middle)
                                .help(account.path)
                            Text(AccountUsageCopy.line(account, nowMs: Int64(Date().timeIntervalSince1970 * 1000)))
                                .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer(minLength: 12)
                    }
                    .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 12)
                }
                SettingsDivider()
                HStack {
                    Spacer(minLength: 0)
                    Button(reading ? AccountUsageCopy.reading : AccountUsageCopy.refreshLabel) {
                        Task { await load(refresh: true) }
                    }
                    .disabled(reading)
                }
                .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 10)
            }
        }
        .task(id: provider) { await load(refresh: false) }
    }

    private func load(refresh: Bool) async {
        reading = true
        defer { reading = false }
        if let read = await model.accountsUsage(refresh: refresh) { usage = read }
    }
}
