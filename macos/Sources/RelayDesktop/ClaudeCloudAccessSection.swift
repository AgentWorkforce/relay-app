import RelayDesktopCore
import SwiftUI

/// Reuses the normal Claude cloud-session opt-in and sign-in on Chat's page.
struct ClaudeChatAccessSection: View {
    @Environment(AppModel.self) private var model
    @State private var error: String?
    @State private var sharingExpanded = false

    var body: some View {
        SettingsSection(title: ClaudeChatAccess.title) {
            if let cloud = model.settings?.claudeCloudSessions {
                ClaudeCloudAccessRow(cloud: cloud, error: $error, isChat: true)
                if let folders = model.settings?.claudeConfigDirs {
                    DisclosureGroup(ClaudeChatAccess.sharing, isExpanded: $sharingExpanded) {
                        ClaudeFoldersSection(folders: folders, isExpanded: .constant(true), showsCloudAccess: false)
                    }.zoomPadding(16)
                }
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Loading chat access settings…").foregroundStyle(.secondary)
                    Button("Try again") { Task { await model.loadSettings() } }
                }.zoomPadding(16)
            }
            if let error {
                Label(error, systemImage: "exclamationmark.circle.fill")
                    .zoomFont(.footnote).foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true).zoomPadding(16)
            }
        }
        .task { await model.loadSettings() }
    }
}

/// Code keeps its original copy and inbox control; Chat exposes the same consent.
struct ClaudeCloudAccessRow: View {
    let cloud: Bool
    @Binding var error: String?
    var isChat = false
    @Environment(AppModel.self) private var model
    @State private var showsInboxDelivery = false

    private var title: String { isChat ? ClaudeChatAccess.allow : ClaudeFolders.cloudTitle }
    private var health: ClaudeCloudHealth? { model.status?.claudeCloud }
    private var presentation: ClaudeChatAccess.Presentation {
        ClaudeChatAccess.presentation(allowed: cloud, health: health)
    }

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            SettingsIcon(systemImage: "cloud")
            VStack(alignment: .leading, spacing: 2) {
                Text(title).zoomFont(.body, weight: .medium)
                Text(isChat ? ClaudeChatAccess.consentDetail + " " + ClaudeChatAccess.permissionDetail : ClaudeFolders.cloudDetail)
                    .zoomFont(.footnote).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if cloud || isChat {
                    Label(isChat ? presentation.status : ClaudeCloudHealthCopy.label(health), systemImage: healthIcon)
                        .zoomFont(.footnote, weight: .semibold).foregroundStyle(healthColor)
                        .zoomPadding(.top, 4)
                    Text(isChat ? presentation.detail : ClaudeCloudHealthCopy.detail(health))
                        .zoomFont(.footnote).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    if cloud && ClaudeCloudHealthCopy.offersSignIn(health) {
                        Button(isChat ? ClaudeChatAccess.signIn : ClaudeCloudHealthCopy.signInLabel) {
                            Task { error = await model.signInToClaudeCode() }
                        }
                        .help(isChat ? ClaudeChatAccess.signInHelp : ClaudeCloudHealthCopy.signInHelp)
                        .zoomPadding(.top, 4)
                    }
                }
                if isChat {
                    if cloud {
                        Button(ClaudeChatAccess.check) {
                            Task { error = await model.setSetting(ClaudeChatAccess.change(allowed: true)) }
                        }.zoomPadding(.top, 4)
                    }
                    Text(ClaudeChatAccess.discoveryDetail).zoomFont(.footnote).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true).zoomPadding(.top, 6)
                } else {
                    Button("Claude Chat inboxes…") { showsInboxDelivery = true }
                        .zoomPadding(.top, 4)
                        .sheet(isPresented: $showsInboxDelivery) { ClaudeInboxSheet() }
                }
            }
            Spacer(minLength: 12)
            Toggle(title, isOn: Binding(get: { cloud }, set: { on in
                Task {
                    error = await model.setSetting(isChat ? ClaudeChatAccess.change(allowed: on) : SettingsChange(claudeCloudSessions: on))
                }
            }))
            .toggleStyle(.switch).labelsHidden().actionCursor()
        }
        .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 12)
    }

    private var healthIcon: String {
        if isChat {
            switch presentation.tone {
            case .working: return "checkmark.circle.fill"
            case .attention: return "exclamationmark.triangle.fill"
            case .neutral: return cloud ? "clock.fill" : "lock.fill"
            }
        }
        switch health?.state {
        case .working?: return "checkmark.circle.fill"
        case .checking?, nil: return "clock.fill"
        case .blocked?, .needsAttention?: return "exclamationmark.triangle.fill"
        }
    }

    private var healthColor: Color {
        if isChat {
            switch presentation.tone {
            case .working: return .green
            case .attention: return .orange
            case .neutral: return .secondary
            }
        }
        switch health?.state {
        case .working?: return .green
        case .checking?, nil: return .secondary
        case .blocked?, .needsAttention?: return .orange
        }
    }
}
