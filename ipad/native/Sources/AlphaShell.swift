import SwiftUI

/// Shared palette for the staging alpha. Production keeps its system appearance.
enum AlphaTheme {
    static let frame = Color(red: 10/255, green: 21/255, blue: 32/255)
    static let background = Color(red: 15/255, green: 27/255, blue: 41/255)
    static let raised = Color(red: 19/255, green: 34/255, blue: 52/255)
    static let field = Color(red: 24/255, green: 42/255, blue: 62/255)
    static let ink = Color(red: 237/255, green: 244/255, blue: 251/255)
    static let muted = Color(red: 168/255, green: 184/255, blue: 200/255)
    static let faint = Color(red: 115/255, green: 131/255, blue: 148/255)
    static let blue = Color(red: 116/255, green: 184/255, blue: 226/255)
    static let orange = Color(red: 206/255, green: 145/255, blue: 120/255)
    static let green = Color(red: 99/255, green: 209/255, blue: 139/255)
    static let red = Color(red: 240/255, green: 114/255, blue: 127/255)
}

enum AlphaPage: String, CaseIterable, Identifiable {
    case orchestrator = "Orchestrator", inbox = "Inbox", sessions = "Sessions", settings = "Settings"
    var id: Self { self }
    var symbol: String {
        switch self {
        case .orchestrator: "house"
        case .inbox: "tray"
        case .sessions: "bubble.left.and.bubble.right"
        case .settings: "gearshape"
        }
    }
}

/// The same drawer stays mounted while root screens and conversations change.
struct AlphaShell<Content: View>: View {
    @ObservedObject var client: RelayClient
    @Binding var page: AlphaPage
    let inboxCount: Int
    let sessionsCount: Int
    let recent: [RelayAgent]
    let navigate: (AlphaPage) -> Void
    let openConversation: (RelayAgent) -> Void
    let newChat: () -> Void
    let search: () -> Void
    let sessionHeader: AnyView?
    /// Set when the page was opened from Skip's thread on Home: the header leads back to it.
    var back: (() -> Void)? = nil
    @ViewBuilder let content: () -> Content
    @State private var drawerOpen = false
    @State private var wideLayout = false

    var body: some View {
        GeometryReader { geometry in
            let wide = geometry.size.width >= 800
            let width = min(310.0, geometry.size.width * 0.79)
            ZStack(alignment: .leading) {
                HStack(spacing: 0) {
                    if wide && drawerOpen { drawer.frame(width: width) }
                    content()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .safeAreaInset(edge: .top, spacing: 0) { header }
                }
                if !wide && drawerOpen {
                    Color.black.opacity(0.45)
                        .onTapGesture { toggleDrawer() }
                        .accessibilityLabel("Close navigation menu")
                        .accessibilityAddTraits(.isButton)
                        .accessibilityAction { toggleDrawer() }
                    drawer.frame(width: width)
                        .transition(.move(edge: .leading))
                }
            }
            .background(AlphaTheme.background)
            .onChange(of: wide, initial: true) { _, value in
                wideLayout = value
                drawerOpen = value
            }
        }
        .foregroundStyle(AlphaTheme.ink)
        .tint(AlphaTheme.blue)
        .preferredColorScheme(.dark)
    }

    @ViewBuilder private var header: some View {
        if let sessionHeader {
            sessionHeader.frame(height: 58).padding(.horizontal, 8).background(AlphaTheme.background)
        } else {
        HStack {
            if let back {
                Button(action: back) {
                    Image(systemName: "chevron.left").font(.system(size: 19, weight: .medium)).frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }.accessibilityLabel("Back to Skip")
            } else {
            Button(action: toggleDrawer) {
                Image(systemName: "line.3.horizontal").frame(width: 44, height: 44)
                    .background(page == .settings ? AlphaTheme.ink.opacity(0.12) : .clear, in: Circle())
                    .overlay {
                        if page == .settings { Circle().stroke(AlphaTheme.ink.opacity(0.12), lineWidth: 0.5) }
                    }
                    .contentShape(Rectangle())
            }
                .accessibilityLabel("Toggle navigation menu")
            }
            Spacer()
            if page == .settings {
                Text("Settings").font(.system(size: 17, weight: .semibold)).accessibilityAddTraits(.isHeader)
                Spacer()
                Color.clear.frame(width: 44, height: 44).accessibilityHidden(true)
            } else {
                Button(action: newChat) { Image(systemName: "square.and.pencil").frame(width: 44, height: 44).contentShape(Rectangle()) }
                    .accessibilityLabel("New chat")
            }
        }
        .font(.system(size: 20))
        .frame(height: page == .settings ? 54 : 44, alignment: .top)
        .padding(.horizontal, page == .settings ? 16 : 8)
        .background(AlphaTheme.background)
        }
    }

    private var drawer: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Agent Relay").font(.system(size: 24, weight: .semibold))
                Spacer()
                Button { search(); closeCompactDrawer() } label: {
                    Image(systemName: "magnifyingglass").frame(width: 44, height: 44).contentShape(Rectangle())
                }.accessibilityLabel("Search sessions")
            }.padding(.leading, 12)
            ScrollView {
                VStack(alignment: .leading, spacing: 3) {
                    ForEach(AlphaPage.allCases) { destination in
                        let count = destination == .inbox ? inboxCount : destination == .sessions ? sessionsCount : 0
                        Button { navigate(destination); closeCompactDrawer() } label: {
                            HStack(spacing: 12) {
                                Image(systemName: destination.symbol).frame(width: 24)
                                Text(destination.rawValue)
                                Spacer()
                                badge(count)
                            }
                            .font(.system(size: 17)).padding(12).frame(minHeight: 48)
                            .background(page == destination ? AlphaTheme.field : .clear, in: RoundedRectangle(cornerRadius: 16))
                            .contentShape(Rectangle())
                        }
                        .accessibilityLabel(destination.rawValue)
                        .accessibilityValue(count > 0 ? "\(count) " + (destination == .inbox ? "pending" : "needs you") : "")
                        .accessibilityAddTraits(page == destination ? .isSelected : [])
                    }
                    Text("Recent chats").font(.caption.weight(.medium)).foregroundStyle(AlphaTheme.muted)
                        .padding(.horizontal, 12).padding(.top, 24).padding(.bottom, 6)
                    if recent.isEmpty {
                        Text("Your conversations will appear here.").font(.subheadline)
                            .foregroundStyle(AlphaTheme.muted).padding(12)
                    }
                    ForEach(recent.prefix(8)) { agent in
                        Button { openConversation(agent); closeCompactDrawer() } label: {
                            Text(client.rowModel(for: agent).title ?? client.displayName(for: agent))
                                .font(.system(size: 17)).lineLimit(1)
                                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).padding(.horizontal, 12)
                                .contentShape(Rectangle())
                        }
                        .accessibilityIdentifier("Alpha recent chat \(agent.name)")
                        .accessibilityValue(agent.subtitle)
                    }
                }
            }
            HStack {
                Button { newChat(); closeCompactDrawer() } label: {
                    Label("New chat", systemImage: "square.and.pencil")
                        .font(.system(size: 16, weight: .semibold)).padding(.horizontal, 18).frame(height: 44)
                        .foregroundStyle(AlphaTheme.background).background(AlphaTheme.blue, in: Capsule())
                }
                Spacer()
                Button { navigate(.settings); closeCompactDrawer() } label: {
                    PersonAvatar(displayName: client.account, handle: client.messagingHandle, url: nil, size: 40, accent: AlphaTheme.blue, accessibilityID: "Alpha account avatar")
                }.accessibilityLabel("Account and settings")
            }.padding(.horizontal, 4)
        }
        .padding(12).background(AlphaTheme.frame).buttonStyle(.plain)
    }

    @ViewBuilder private func badge(_ count: Int) -> some View {
        if count > 0 {
            Text(count.formatted()).font(.system(size: 13, weight: .semibold).monospacedDigit())
                .foregroundStyle(AlphaTheme.background).padding(.horizontal, 7).frame(minWidth: 22, minHeight: 22)
                .background(AlphaTheme.orange, in: Capsule())
        }
    }
    private func toggleDrawer() { withAnimation(.easeInOut(duration: 0.22)) { drawerOpen.toggle() } }
    private func closeCompactDrawer() {
        // Wide layouts keep navigation visible after choosing a destination.
        if !wideLayout { withAnimation { drawerOpen = false } }
    }
}

struct AlphaFloatingAction: View {
    let symbol: String
    let label: String
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 20)).frame(width: 52, height: 52)
                .background(AlphaTheme.field, in: Circle())
                .overlay(Circle().stroke(AlphaTheme.blue.opacity(0.2)))
        }.buttonStyle(.plain).accessibilityLabel(label).padding(20)
    }
}

/// Existing chat and sign-in surfaces adopt the alpha palette without changing production.
enum RelaySurface {
    static var background: Color {
        #if RELAY_STAGING
        AlphaTheme.background
        #else
        Color(.systemBackground)
        #endif
    }
    static var grouped: Color {
        #if RELAY_STAGING
        AlphaTheme.background
        #else
        Color(.systemGroupedBackground)
        #endif
    }
    static var secondary: Color {
        #if RELAY_STAGING
        AlphaTheme.field
        #else
        Color(.secondarySystemGroupedBackground)
        #endif
    }
}
