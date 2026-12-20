import RelayDesktopCore
import SwiftUI

// MARK: - Account usage

/// Each Claude Code folder's or Codex home's subscription usage
/// (`accounts.usage`), one row per account titled with its email, read when
/// the page opens, again on Refresh and when an added account shows up.
struct AccountUsageSection: View {
    let provider: String
    @Environment(AppModel.self) private var model

    var body: some View {
        let usage = model.accountsUsage
        let reading = model.isReadingAccountsUsage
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
                            Text(AccountTitle.title(path: account.path, email: account.email, home: NSHomeDirectory()))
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
                        Task { await model.readAccountsUsage(refresh: true) }
                    }
                    .disabled(reading)
                }
                .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 10)
            }
        }
        .task(id: provider) { await model.readAccountsUsage(refresh: false) }
    }
}
