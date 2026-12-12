import SwiftUI

/// The drawer and Inbox share one canonical read, scoped to this account session.
struct AlphaInboxHost<Content: View>: View {
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var inbox: OwnerApprovalInbox
    @ViewBuilder let content: (OwnerApprovalInbox) -> Content

    init(client: RelayClient, @ViewBuilder content: @escaping (OwnerApprovalInbox) -> Content) {
        _inbox = StateObject(wrappedValue: OwnerApprovalInbox(service: client.ownerApprovalService))
        self.content = content
    }
    var body: some View {
        content(inbox)
            .task {
                await refresh()
                while !Task.isCancelled {
                    do { try await Task.sleep(for: .seconds(30)) } catch { return }
                    await refresh()
                }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase != .active { inbox.reset() }
                else { Task { await refresh() } }
            }
            .onReceive(NotificationCenter.default.publisher(for: RelayPushState.notificationArrived)) { _ in
                Task { await refresh() }
            }
            .onDisappear { inbox.reset() }
    }
    private func refresh() async {
        guard scenePhase == .active, inbox.review == nil, !Task.isCancelled else { return }
        await inbox.load()
    }
}
