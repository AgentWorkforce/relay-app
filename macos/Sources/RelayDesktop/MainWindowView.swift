import AppKit
import RelayDesktopCore
import SwiftUI

struct MainWindowView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    private let updater = AppUpdater.shared

    var body: some View {
        Group {
            switch model.phase {
            case .attached, .preparingSessions:
                if model.signingOut { SigningOutView() } else { connected }
            default:
                SignInView()
            }
        }
        .buttonStyle(NativeActionButtonStyle(base: DefaultButtonStyle()))
        .foregroundStyle(CloudTheme.foreground)
        .tint(CloudTheme.primary).accentColor(CloudTheme.primary)
        .background(CloudTheme.background)
        // The window's smallest size grows with the zoom, up to the screen.
        .frame(minWidth: minimumSize.width, minHeight: minimumSize.height)
        // SwiftUI can route links to this scene before the app delegate.
        .onOpenURL { model.openConnection($0) }
        // Everything that runs for the window runs only while it is on screen.
        .tracksWindowVisibility { model.windowVisibilityChanged($0) }
        .onDisappear { model.windowVisibilityChanged(false) }
        .onChange(of: model.phase) { if $0 == .signedOut { model.tools.reset() } }
        .task(id: model.phase) {
            if model.phase == .attached || model.phase == .preparingSessions { await model.refreshVisibleState() }
        }
    }

    /// 980 by 650 at 100%; `MIN_WINDOW` in `gtk/src/ui/zoom.rs`.
    static let actualMinimumSize = CGSize(width: 980, height: 650)

    private var minimumSize: CGSize { zoom.fitted(Self.actualMinimumSize, in: UIZoom.usableMainScreen) }

    private var connected: some View {
        // Skip lives on Home now; the panel beside every page is gone.
        workspace
        // The panel follows the signed-in person and workspace: another one
        // clears it before anything of theirs is read.
        .task(id: "\(skipIdentity)|\(model.isCoreConnected)") {
            guard model.isCoreConnected else { return }
            model.skipPanel.perform = { [weak model] action in model?.performSkipAction(action) ?? false }
            await model.skipPanel.run(identity: skipIdentity)
        }
        .onChange(of: skipPage, initial: true) { if let page = skipPage { model.skipPanel.show(page) } }
        .onChange(of: model.isCoreConnected) { model.skipPanel.connectionChanged() }
        .onChange(of: model.skipPanel.isEnabled, initial: true) { _, enabled in
            if !enabled, model.page == .home { model.showLocalSessions(search: "") }
        }
    }

    /// Home, as Skip is told about it. Only Home talks to Skip.
    private var skipPage: SkipPageSnapshot? {
        guard model.skipPanel.isEnabled, model.page == .home else { return nil }
        let rows = model.sessionSearchSource.rows(model: model, relay: model.relay).values
        let sessions = SkipPageDescriber.sessions(Array(rows.prefix(60)), search: "")
        return SkipPageSnapshot(key: "local-assistant", title: "Skip", text: sessions.text, basis: sessions.basis)
    }

    /// Whose pages these are: another site, person or workspace starts
    /// over. A core reconnect does not; the panel lets go of what it was
    /// asking (`connectionChanged`) and keeps the conversations.
    private var skipIdentity: String {
        "\(model.siteURL)|\(model.accountID ?? "")|\(model.workspaceID ?? "")"
    }

    private var workspace: some View {
        ToolsOnboardingHost(
            tools: model.tools,
            identity: "\(model.siteURL)|\(model.accountID ?? "")|\(model.workspaceID ?? "")",
            isCoreConnected: model.isCoreConnected,
            isSignedIn: model.account.canChooseProviders
        ) {
            WorkspaceShell(
                relay: model.relay,
                updater: updater
            ) {
                VStack(alignment: .leading, spacing: 0) {
                    switch model.page {
                    case .home: HomePage()
                    case .machine(let id):
                        // Another person or workspace starts the page over:
                        // no session opened for the last one stays on screen.
                        MachinePage(machineID: id).id("\(model.readIdentity)|\(id)")
                    case .chat: ChatPage(relay: model.relay).id(model.relay.sendAccountToken)
                    case .sessions: LocalSessionsView(relay: model.relay)
                    case .settings(let pane): SettingsPaneView(pane: pane)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            .messageComposer(model.relay, model: model)
        }
    }
}
