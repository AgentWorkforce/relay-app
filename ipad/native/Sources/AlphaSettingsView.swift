#if RELAY_STAGING
import SwiftUI

/// Native Alpha settings. Prototype-only preferences remain visibly unavailable;
/// account and connection actions use the existing client and account pages.
struct AlphaSettingsView: View {
    @Environment(\.displayScale) private var displayScale
    @ObservedObject var client: RelayClient
    let privacyURL: URL
    let supportURL: URL
    let reconnect: () -> Void
    let logOut: () -> Void
    let enableSummaries: () -> Void
    let continueSignIn: () -> Void
    let deleteAccount: () -> Void
    @State private var showTeammates = false
    @State private var showLicenses = false
    @State private var confirmLogOut = false

    private var profile: WorkspacePerson? { client.settingsAccountProfile }
    private var displayName: String {
        guard let name = profile?.displayName, !name.isEmpty else { return client.account }
        return name
    }
    private var version: String {
        let info = Bundle.main.infoDictionary ?? [:]
        return "\(info["CFBundleShortVersionString"] as? String ?? "1.1") (\(info["CFBundleVersion"] as? String ?? ""))"
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                profileHeader
                section("Account") {
                    row("Workspace", icon: "building.2", value: client.workspace)
                    separator
                    action("Teammates", icon: "person.2") { showTeammates = true }
                }
                section("Notifications", note: "Notification preferences aren't available in Alpha.") {
                    unavailableToggle("When an agent needs you", icon: "hand.raised")
                    separator
                    unavailableToggle("When an agent finishes", icon: "checkmark.circle")
                    separator
                    unavailableToggle("Messages from teammates", icon: "bubble.left.and.bubble.right")
                }
                section("Agents", note: "Choose a machine when starting an agent. Shared-machine permissions can't be changed in Alpha.") {
                    row("Start new agents on", icon: "desktopcomputer", value: "Choose each time")
                    separator
                    unavailableToggle("Teammates can start agents", icon: "person.badge.plus")
                }
                section("Sharing and privacy", note: "Session-sharing and usage-report preferences aren't available in Alpha.") {
                    row("Share sessions", icon: "square.and.arrow.up", value: "Unavailable")
                    separator
                    unavailableToggle("Share usage reports", icon: "chart.bar")
                    separator
                    summaryAccess
                    separator
                    Link(destination: privacyURL) { row("Privacy policy", icon: "hand.raised.square", chevron: true) }
                }
                section("About") {
                    Link(destination: supportURL) { row("Help and support", icon: "questionmark.circle", chevron: true) }
                    separator
                    row("Version", icon: "info.circle", value: version)
                    separator
                    action("Open-source licenses", icon: "doc.text") { showLicenses = true }
                }
                section("Connection") {
                    row("Status", icon: "network", value: client.connected ? "Connected" : "Offline")
                    separator
                    action("Reconnect", icon: "arrow.clockwise", chevron: false, action: reconnect)
                    separator
                    row("Environment", icon: "testtube.2", value: "Staging Alpha")
                }
                section(nil) {
                    action("Log out", icon: "rectangle.portrait.and.arrow.right", danger: true, chevron: false) {
                        confirmLogOut = true
                    }
                }
                section(nil) {
                    action("Delete account", icon: "person.crop.circle.badge.minus", danger: true, chevron: false, action: deleteAccount)
                }
                Text("Agent Relay Mobile connects directly to Relaycast. An internet connection is required.")
                    .font(.system(size: 13)).foregroundStyle(AlphaTheme.faint)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12).padding(.top, 16)
            }
            .frame(maxWidth: 640)
            .padding(.horizontal, 16).padding(.bottom, 48)
            .frame(maxWidth: .infinity)
        }
        .background(AlphaTheme.background)
        .foregroundStyle(AlphaTheme.ink)
        .tint(AlphaTheme.blue)
        .buttonStyle(.plain)
        .accessibilityIdentifier("Alpha settings")
        .navigationTitle("Settings")
        .navigationBarTitleDisplayMode(.inline)
        .alert("Log out?", isPresented: $confirmLogOut) {
            Button("Log out", role: .destructive, action: logOut)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Your agents keep running on your machines.")
        }
        .sheet(isPresented: $showTeammates) { teammates }
        .sheet(isPresented: $showLicenses) { licenses }
    }

    private var profileHeader: some View {
        VStack(spacing: 0) {
            PersonAvatar(displayName: displayName, handle: client.messagingHandle, url: profile?.avatarURL,
                         size: 88, accent: AlphaTheme.blue, accessibilityID: "Settings profile photo")
                .padding(.bottom, 12)
            Text(displayName).font(.system(size: 24, weight: .semibold))
                .multilineTextAlignment(.center).accessibilityIdentifier("Settings profile name")
            if !client.messagingHandle.isEmpty {
                Text("@" + client.messagingHandle).font(.system(size: 15)).foregroundStyle(AlphaTheme.muted)
                    .lineLimit(1).padding(.top, 2)
            }
            Text("Edit profile").font(.system(size: 14, weight: .medium))
                .padding(.horizontal, 14).padding(.vertical, 7)
                .overlay(Capsule().stroke(AlphaTheme.blue.opacity(0.28), lineWidth: 1 / displayScale))
                .foregroundStyle(AlphaTheme.muted).padding(.top, 12)
                .accessibilityLabel("Edit profile, unavailable in Alpha")
            Text("Profile editing isn't available in Alpha.")
                .font(.system(size: 13)).foregroundStyle(AlphaTheme.faint).padding(.top, 8)
        }
        .frame(maxWidth: .infinity).padding(.top, 8).padding(.bottom, 4)
    }

    @ViewBuilder private var summaryAccess: some View {
        if client.canLoadSummaries {
            row("Session summaries", icon: "text.alignleft", value: "Enabled")
        } else if client.verificationURL != nil {
            action("Continue sign-in", icon: "text.alignleft", action: continueSignIn)
            if !client.userCode.isEmpty {
                Text(client.userCode).font(.caption.monospaced().bold()).padding(.horizontal, 48)
            }
            Text(client.signInStatus).font(.caption).foregroundStyle(AlphaTheme.muted)
                .padding(.horizontal, 12).padding(.bottom, 12)
        } else {
            action(client.busy ? "Starting…" : client.hasSavedCloudCredential ? "Finish Cloud sign-in" : "Enable summaries",
                   icon: "text.alignleft", action: enableSummaries).disabled(client.busy)
        }
    }

    private func section<Content: View>(_ title: String?, note: String? = nil,
                                       @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let title {
                Text(title).font(.system(size: 13, weight: .medium)).foregroundStyle(AlphaTheme.faint)
                    .padding(.horizontal, 12).padding(.bottom, 8).accessibilityAddTraits(.isHeader)
            }
            VStack(spacing: 0, content: content)
                .background(AlphaTheme.field, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            if let note {
                Text(note).font(.system(size: 13)).foregroundStyle(AlphaTheme.faint)
                    .padding(.horizontal, 12).padding(.top, 8)
            }
        }.padding(.top, 24)
    }

    private var separator: some View {
        Rectangle().fill(AlphaTheme.blue.opacity(0.16)).frame(height: 1 / displayScale).padding(.leading, 48)
    }

    private func row(_ title: String, icon: String, value: String? = nil,
                     danger: Bool = false, chevron: Bool = false) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).font(.system(size: 20)).frame(width: 24, height: 24)
            Text(title).font(.system(size: 17)).multilineTextAlignment(.leading)
            Spacer(minLength: 0)
            if let value {
                Text(value).font(.system(size: 17)).foregroundStyle(AlphaTheme.muted)
                    .multilineTextAlignment(.trailing).lineLimit(2).layoutPriority(1)
            }
            if chevron {
                Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold)).foregroundStyle(AlphaTheme.faint)
            }
        }
        .foregroundStyle(danger ? AlphaTheme.red : AlphaTheme.ink)
        .padding(.horizontal, 12).padding(.vertical, 8).frame(minHeight: 52)
        .contentShape(Rectangle())
    }

    private func action(_ title: String, icon: String, danger: Bool = false,
                        chevron: Bool = true, action: @escaping () -> Void) -> some View {
        Button(action: action) { row(title, icon: icon, danger: danger, chevron: chevron) }
            .accessibilityLabel(title)
    }

    private func unavailableToggle(_ title: String, icon: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon).font(.system(size: 20)).frame(width: 24, height: 24)
            Toggle(title, isOn: .constant(false)).font(.system(size: 17))
                .disabled(true).accessibilityValue("Unavailable").accessibilityHint("Not available in Alpha")
        }.padding(.horizontal, 12).padding(.vertical, 8).frame(minHeight: 52)
    }

    private var teammates: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 0) {
                    if client.settingsPeople.isEmpty {
                        Text("No teammate profiles are available right now.")
                            .foregroundStyle(AlphaTheme.muted).padding(24)
                    } else {
                        ForEach(client.settingsPeople, id: \.handle) { person in
                            HStack(spacing: 12) {
                                PersonAvatar(displayName: person.displayName, handle: person.handle, url: person.avatarURL,
                                             size: 40, accent: AlphaTheme.blue, accessibilityID: "Teammate " + person.handle)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(person.displayName.isEmpty ? person.handle : person.displayName)
                                    Text("@" + person.handle).font(.subheadline).foregroundStyle(AlphaTheme.muted)
                                }
                                Spacer()
                            }.padding(12)
                        }
                    }
                }.padding(16)
            }
            .background(AlphaTheme.background).foregroundStyle(AlphaTheme.ink)
            .navigationTitle("Teammates").navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar { Button("Close") { showTeammates = false } }
        }.tint(AlphaTheme.blue).preferredColorScheme(.dark)
    }

    private var licenses: some View {
        NavigationStack {
            ScrollView {
                if let url = Bundle.main.url(forResource: "ThirdPartyNotices", withExtension: "txt"),
                   let notices = try? String(contentsOf: url, encoding: .utf8) {
                    Text(notices).font(.footnote).textSelection(.enabled).padding()
                } else {
                    Text("License information is unavailable.").padding()
                }
            }
            .background(AlphaTheme.background).foregroundStyle(AlphaTheme.ink)
            .navigationTitle("Open-source licenses").navigationBarTitleDisplayMode(.inline)
            .toolbar(.visible, for: .navigationBar)
            .toolbar { Button("Close") { showLicenses = false } }
        }.tint(AlphaTheme.blue).preferredColorScheme(.dark)
    }
}
#endif
