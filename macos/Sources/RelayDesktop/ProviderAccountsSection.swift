import RelayDesktopCore
import SwiftUI

// MARK: - Provider accounts

/// Adds another account for a provider whose login lives in a folder of its
/// own (`provider_account.add`): Grok, Copilot CLI and Pi. A refusal,
/// Linux's "run this" included, shows under the row as the core worded it.
struct ProviderAccountsSection: View {
    let providerID: String
    @Environment(AppModel.self) private var model
    @State private var error: String?
    @State private var note: String?

    var body: some View {
        SettingsSection(title: ProviderAccounts.sectionTitle) {
            VStack(spacing: 0) {
                HStack(alignment: .top, spacing: 14) {
                    SettingsIcon(systemImage: "person.2")
                    VStack(alignment: .leading, spacing: 4) {
                        Text(ProviderAccounts.title(providerID)).zoomFont(.body, weight: .medium)
                        Text(ProviderAccounts.detail(providerID))
                            .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 12)
                    Button(ProviderAccounts.addLabel(providerID)) { addAccount() }
                        .help(ProviderAccounts.addHelp(providerID))
                }
                .zoomPadding(16)
                if let note {
                    SettingsDivider()
                    Label(note, systemImage: "person.crop.circle.badge.plus")
                        .zoomFont(.footnote).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .zoomPadding(16)
                }
                if let error {
                    SettingsDivider()
                    Label(error, systemImage: "exclamationmark.circle.fill")
                        .zoomFont(.footnote).foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .zoomPadding(16)
                }
            }
        }
    }

    private func addAccount() {
        Task {
            switch await model.addProviderAccount(providerID) {
            case .success(let added):
                error = nil
                note = ProviderAccounts.signInOpened(providerID, run: added.run)
            case .failure(let refusal):
                note = nil
                error = refusal.message
            }
        }
    }
}
