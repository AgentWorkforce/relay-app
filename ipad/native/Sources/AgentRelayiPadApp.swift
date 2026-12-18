import SwiftUI
import UserNotifications

@MainActor final class RelayPushState {
    static let shared = RelayPushState(defaults: .standard)
    var token: String?
    var pendingConversationID: String? {
        // A thread waits only with its own conversation.
        didSet { if pendingThread?.conversationID != pendingConversationID { pendingThread = nil } }
    }
    /// The thread of a tapped thread reply notification, opened over its DM.
    private(set) var pendingThread: DMThreadEvent?
    /// A tapped channel notification, opened once the channel list loads.
    var pendingChannelName: String?
    /// The channel on screen, whose pushes update it in place.
    var openChannelName: String?
    var pendingOwnerInbox = false
    private var ownerInboxJournal: OwnerInboxPushJournal
    init(defaults: UserDefaults? = nil) { ownerInboxJournal = OwnerInboxPushJournal(defaults: defaults) }

    func receiveOwnerInboxPush(_ hint: OwnerInboxPush, tapped: Bool) -> Bool {
        if tapped { pendingOwnerInbox = true }
        return ownerInboxJournal.receive(hint)
    }
    func takePendingOwnerInbox(signedIn: Bool) -> Bool {
        guard signedIn, pendingOwnerInbox else { return false }
        pendingOwnerInbox = false
        return true
    }

    /// Keep a notification pending until roster or person enrichment makes
    /// its peer available. Consume it once, before starting navigation work.
    func takePendingConversation(resolve: (String) -> RelayAgent?) -> RelayAgent? {
        takePendingNotification(resolve: resolve)?.agent
    }

    /// The DM to open and, for a thread reply notification, the thread to
    /// open over it. Consumed once, like `takePendingConversation`.
    func takePendingNotification(resolve: (String) -> RelayAgent?) -> (agent: RelayAgent, thread: DMThreadEvent?)? {
        guard let id = pendingConversationID, let agent = resolve(id) else { return nil }
        let thread = pendingThread
        pendingConversationID = nil
        return (agent, thread)
    }

    /// A tapped notification: a thread reply opens its thread, any other DM
    /// its conversation, a channel the app.
    func open(_ target: RelayNotificationTarget) {
        switch target {
        case .thread(let event):
            pendingConversationID = event.conversationID
            pendingThread = event
            NotificationCenter.default.post(name: Self.openConversation, object: event.conversationID)
        case .conversation(let id):
            pendingConversationID = id
            pendingThread = nil
            NotificationCenter.default.post(name: Self.openConversation, object: id)
        case .channel(let name):
            pendingChannelName = name
            NotificationCenter.default.post(name: Self.openChannel, object: name)
        }
    }
    static let tokenDidChange = Notification.Name("relay.pushTokenDidChange")
    static let openConversation = Notification.Name("relay.openConversation")
    static let messageArrived = Notification.Name("relay.messageArrived")
    /// Pushes carry no approval authority; the alpha re-reads its owner Inbox.
    static let notificationArrived = Notification.Name("relay.notificationArrived")
    /// A DM thread reply; its object is the `DMThreadEvent`.
    static let threadReplyArrived = Notification.Name("relay.threadReplyArrived")
    static let openChannel = Notification.Name("relay.openChannel")
    static let openOwnerInbox = Notification.Name("relay.openOwnerInbox")
    static let channelMessageArrived = Notification.Name("relay.channelMessageArrived")
}

final class RelayAppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        MainActor.assumeIsolated {
            StartupTrace.launched()
            // Look up the App Store storefront now so the CallKit China check
            // (VoiceCallPolicy) has its answer before the first call starts.
            VoiceCallStorefront.shared.start()
        }
        return true
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter,
                                willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        let userInfo = notification.request.content.userInfo
        #if RELAY_STAGING
        if let hint = OwnerInboxPush(userInfo) {
            Task { @MainActor in
                let first = RelayPushState.shared.receiveOwnerInboxPush(hint, tapped: false)
                if first { NotificationCenter.default.post(name: RelayPushState.notificationArrived, object: nil) }
                completionHandler(first ? [.banner, .sound, .list] : [])
            }
            return
        }
        #endif
        notifyMessageArrival(userInfo)
        // A message in the open channel already appears in the chat.
        let channel = userInfo["channel_name"] as? String
        let isOpenChannel = channel != nil && MainActor.assumeIsolated { RelayPushState.shared.openChannelName == channel }
        completionHandler(isOpenChannel ? [] : [.banner, .sound, .list])
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter,
                                didReceive response: UNNotificationResponse,
                                withCompletionHandler completionHandler: @escaping () -> Void) {
        let userInfo = response.notification.request.content.userInfo
        #if RELAY_STAGING
        if let hint = OwnerInboxPush(userInfo) {
            Task { @MainActor in
                _ = RelayPushState.shared.receiveOwnerInboxPush(hint, tapped: true)
                NotificationCenter.default.post(name: RelayPushState.notificationArrived, object: nil)
                NotificationCenter.default.post(name: RelayPushState.openOwnerInbox, object: nil)
                completionHandler()
            }
            return
        }
        #endif
        notifyOwnerInboxChange()
        if let target = RelayNotificationTarget(userInfo) {
            Task { @MainActor in RelayPushState.shared.open(target) }
        }
        completionHandler()
    }

    func application(_ application: UIApplication,
                     didReceiveRemoteNotification userInfo: [AnyHashable: Any],
                     fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void) {
        notifyMessageArrival(userInfo)
        completionHandler(userInfo["conversation_id"] == nil && userInfo["channel_name"] == nil ? .noData : .newData)
    }

    private func notifyOwnerInboxChange() {
        Task { @MainActor in
            NotificationCenter.default.post(name: RelayPushState.notificationArrived, object: nil)
        }
    }

    private func notifyMessageArrival(_ userInfo: [AnyHashable: Any]) {
        notifyOwnerInboxChange()
        if let channel = userInfo["channel_name"] as? String, userInfo["conversation_id"] == nil {
            Task { @MainActor in
                NotificationCenter.default.post(name: RelayPushState.channelMessageArrived, object: channel)
            }
            return
        }
        guard let conversationID = userInfo["conversation_id"] as? String else { return }
        if let reply = DMThreadEvent(userInfo) {
            Task { @MainActor in
                NotificationCenter.default.post(name: RelayPushState.threadReplyArrived, object: reply)
            }
            return
        }
        Task { @MainActor in
            NotificationCenter.default.post(name: RelayPushState.messageArrived, object: conversationID)
        }
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        let token = deviceToken.map { String(format: "%02x", $0) }.joined()
        Task { @MainActor in
            RelayPushState.shared.token = token
            NotificationCenter.default.post(name: RelayPushState.tokenDidChange, object: token)
        }
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        NSLog("Agent Relay push registration failed: %@", error.localizedDescription)
    }
}

@main struct AgentRelayiPadApp: App {
    @UIApplicationDelegateAdaptor(RelayAppDelegate.self) private var appDelegate
    var body: some Scene {
        WindowGroup {
            #if RELAY_STAGING
            RelayWorkspaceView().preferredColorScheme(.dark).tint(AlphaTheme.blue)
            #else
            RelayWorkspaceView()
            #endif
        }
    }
}
