import SwiftUI
import UIKit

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
                // A notification or Control Center only makes the app inactive; nothing changes.
                switch phase {
                case .background:
                    let time = BackgroundTime()
                    Task { await inbox.leave(); time.end() }
                case .active: Task { await inbox.resume() }
                default: break
                }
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

/// Keeps the app running long enough to finish sending a decision after it is left.
@MainActor private final class BackgroundTime {
    private var id = UIBackgroundTaskIdentifier.invalid
    init() {
        id = UIApplication.shared.beginBackgroundTask(withName: "Owner Inbox decision") { [weak self] in
            MainActor.assumeIsolated { self?.end() }
        }
    }
    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
