import RelayDesktopCore
import SwiftUI

/// After Claude Desktop Chat is chosen, the short handoff for the Agent Relay
/// plugin the person adds to their Claude account. The package comes from the
/// signed-in site; only this button opens Claude's page.
struct ClaudeChatPluginHandoff: View {
    let plugin: ClaudeChatPlugin?
    @Environment(\.openURL) private var openURL
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(ClaudeChatPlugin.heading).zoomFont(size: 13, weight: .semibold)
            if let plugin {
                Text(ClaudeChatPlugin.intro).fixedSize(horizontal: false, vertical: true)
                Text(plugin.destination).zoomFont(.footnote)
                Text(plugin.steps[0]).fixedSize(horizontal: false, vertical: true)
                Button(ClaudeChatPlugin.action) { openURL(ClaudeChatPlugin.pluginsURL) }
                DisclosureGroup(ClaudeChatPlugin.fallback) {
                    VStack(alignment: .leading, spacing: 8) {
                        Button(copied ? "Copied" : ClaudeChatPlugin.copy) {
                            copied = RelayClipboard.copy(ClaudeChatPlugin.marketplace)
                        }
                        ForEach(Array(plugin.steps.dropFirst().enumerated()), id: \.offset) { index, step in
                            Text("\(index + 1). \(step)").textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }.padding(.top, 6)
                }
                Text(ClaudeChatPlugin.organizationNote).zoomFont(.footnote)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Text(ClaudeChatPlugin.unavailable).fixedSize(horizontal: false, vertical: true)
            }
        }
        .zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
    }
}
