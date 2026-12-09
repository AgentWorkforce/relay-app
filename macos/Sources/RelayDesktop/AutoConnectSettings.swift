import RelayDesktopCore
import SwiftUI

/// Messaging enrollment and transcript upload are separate owner choices.
struct AutoConnectSettings: View {
    @Environment(AppModel.self) private var model
    private var followsUploadPolicy: Bool? { model.status?.autoConnect?.followsUploadPolicy }

    var body: some View {
        SettingsSection(title: "Relay messaging") {
            SettingsToggleRow(
                title: "Automatically connect sessions to Relay",
                detail: detail,
                systemImage: "antenna.radiowaves.left.and.right",
                notice: model.settingErrors["auto_activate"],
                isPending: model.isSettingPending("auto_activate"),
                organization: OrganizationPolicyCopy.note(model.settings?.organizationPolicy, "auto_activate"),
                locked: model.settings == nil || OrganizationPolicyCopy.isLocked(model.settings?.organizationPolicy, "auto_activate"),
                isOn: Binding(
                    get: { model.settings?.autoActivate ?? false },
                    set: { enabled in Task {
                        if await model.setSetting(SettingsChange(autoActivate: enabled)) == nil { await model.refreshStatus() }
                    } }
                )
            )
        }
    }

    private var detail: String {
        switch followsUploadPolicy {
        case .some(let follows):
            follows
                ? "Currently only sessions included by Upload policy connect automatically. Changing this setting makes automatic connections independent of Upload policy. Existing connections stay as they are."
                : "Let supported coding sessions connect automatically so other agents can message them. Upload policy separately controls history sharing. Existing connections stay as they are."
        case .none:
            "Let supported coding sessions connect automatically so other agents can message them. This core connects only sessions included by Upload policy. Existing connections stay as they are."
        }
    }
}
