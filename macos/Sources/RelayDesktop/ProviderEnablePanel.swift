import RelayDesktopCore
import SwiftUI

/// The real catalog, grouped by setup and detection rather than mock connections.
struct ProviderEnablePanel: View {
    static let detail = "The coding agents on this Mac that Agent Relay reads, messages and starts."
    var tools: ToolsModel

    private func isSetUp(_ tool: ToolIntegration) -> Bool {
        tools.sidebarProviders.contains { $0.id == tool.id }
            && ProviderConnectionState(tool, accountHealth: tools.report?.accountHealth) != .off
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            if tools.report == nil {
                Text("Loading providers…").zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            } else {
                group("Set up", providers: tools.overviewProviders.filter(isSetUp), empty: true)
                group("Found on this Mac", providers: tools.overviewProviders.filter { !isSetUp($0) && $0.detected })
                group("Also works with", providers: tools.overviewProviders.filter { !isSetUp($0) && !$0.detected })
            }
        }
    }

    @ViewBuilder private func group(_ title: String, providers: [ToolIntegration], empty: Bool = false) -> some View {
        if !providers.isEmpty || empty {
            SettingsSection(title: title) {
                VStack(spacing: 0) {
                    if providers.isEmpty {
                        SettingsUnavailableRow(title: "No agent is set up yet", detail: "Connect one below to see its sessions and message it.")
                    }
                    ForEach(Array(providers.enumerated()), id: \.element.id) { index, provider in
                        if index > 0 { SettingsDivider() }
                        row(provider)
                    }
                }
            }
        }
    }

    private func row(_ provider: ToolIntegration) -> some View {
        let presentation = ProviderConnectionPresentation(provider, health: tools.report?.accountHealth,
                                                          workspaceError: tools.report?.workspaceError)
        let state = ProviderConnectionState(provider, accountHealth: tools.report?.accountHealth)
        return HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    AgentIconView(source: provider.id, size: 22).accessibilityHidden(true)
                    Text(provider.name).zoomFont(size: 13, weight: .medium)
                }
                Text(tools.addFailures[provider.id] ?? (isSetUp(provider) ? presentation.status : provider.detected ? "Installed on this Mac" : "Not installed on this Mac"))
                    .zoomFont(size: 12).foregroundStyle(tools.addFailures[provider.id] == nil ? CloudTheme.secondary : CloudTheme.warning)
                    .zoomPadding(.leading, 30).fixedSize(horizontal: false, vertical: true)
            }.frame(maxWidth: .infinity, alignment: .leading)
            if tools.managingID == provider.id {
                ProgressView().controlSize(.small).accessibilityLabel("Connecting \(provider.name)")
            } else if isSetUp(provider) {
                Button { tools.showProvider(provider.id) } label: {
                    HStack(spacing: 6) {
                        Circle().fill(state.color).zoomFrame(width: 6, height: 6)
                        Text(presentation.status).zoomFont(size: 12)
                        Image(systemName: "chevron.right").zoomFont(size: 12)
                    }.foregroundStyle(CloudTheme.secondary)
                }.buttonStyle(.plain).accessibilityLabel("\(provider.name), \(presentation.status)")
            } else {
                Button(provider.detected ? "Connect" : "Set up") {
                    let actions = tools.actions(for: provider)
                    if let action = ["install", "repair", "enable"].first(where: actions.contains) {
                        Task { await tools.manage(provider.id, action: action) }
                    } else { tools.showProvider(provider.id) }
                }.disabled(tools.isWorking).accessibilityLabel("Set up \(provider.name)")
            }
        }
        .zoomPadding(.horizontal, 16).zoomPadding(.vertical, 12)
        .contentShape(Rectangle())
        .onTapGesture { if isSetUp(provider) { tools.showProvider(provider.id) } }
    }
}
