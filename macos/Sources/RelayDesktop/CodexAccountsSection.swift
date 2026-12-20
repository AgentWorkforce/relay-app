import RelayDesktopCore
import SwiftUI

// MARK: - Codex accounts

/// Adds another Codex account: a new `.codex-<n>` home and Codex's own
/// sign-in for it (`codex_account.add`). A refusal, Linux's "run this"
/// included, shows under the row as the core worded it.
struct CodexAccountsSection: View {
    @Environment(AppModel.self) private var model
    @State private var error: String?
    @State private var note: String?

    var body: some View {
        SettingsSection(title: CodexAccounts.sectionTitle) {
            VStack(spacing: 0) {
                HStack(alignment: .top, spacing: 14) {
                    SettingsIcon(systemImage: "person.2")
                    VStack(alignment: .leading, spacing: 4) {
                        Text(CodexAccounts.title).zoomFont(.body, weight: .medium)
                        Text(CodexAccounts.detail)
                            .zoomFont(.footnote).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 12)
                    Button(CodexAccounts.addLabel) { addAccount() }
                        .help(CodexAccounts.addHelp)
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
            switch await model.addCodexAccount() {
            case .success(let path):
                error = nil
                note = CodexAccounts.signInOpened(path, home: NSHomeDirectory())
            case .failure(let refusal):
                note = nil
                error = refusal.message
            }
        }
    }
}
