import SwiftUI

/// Under the header while an automatic install is scheduled or an update
/// downloaded ahead waits for Update now, for when notifications are off.
/// The GTK counterpart is `render_update_banner` in
/// `gtk/src/ui/auto_update/banner.rs`.
struct AutomaticUpdateBanner: View {
    @Environment(AppModel.self) private var model
    var updater: AppUpdater
    let message: String
    /// Later is offered while an install is scheduled.
    let scheduled: Bool

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "arrow.down.circle").foregroundStyle(CloudTheme.secondary)
            Text(message)
                .zoomFont(size: 11)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if scheduled {
                Button("Later") { updater.automaticInstallLater() }
                    .buttonStyle(.bordered)
            }
            // Asks to confirm in Software updates, as Update does.
            Button("Update now") {
                model.showSettingsWindow(.about)
                updater.confirmUpdate()
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle())
        }
        .zoomPadding(.horizontal, 24)
        .zoomPadding(.vertical, 10)
    }
}
