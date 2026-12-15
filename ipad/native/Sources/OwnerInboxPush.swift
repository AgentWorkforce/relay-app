import Foundation
import CoreFoundation

/// The generic receiver sends a refresh hint, never request content or authority.
struct OwnerInboxPush: Equatable {
    let notificationID: String
    init?(_ userInfo: [AnyHashable: Any]) {
        guard let hint = userInfo["owner_inbox"] as? [String: Any],
              let version = hint["version"] as? NSNumber,
              CFGetTypeID(version) != CFBooleanGetTypeID(), version == 1,
              let id = hint["notification_id"] as? String,
              id.range(of: "^[A-Za-z0-9_-]{1,128}$", options: .regularExpression) != nil else { return nil }
        notificationID = id
    }
}

/// Bounded display journal containing only opaque IDs, never approval content.
/// A tap still opens Inbox after a previous display or an app relaunch.
struct OwnerInboxPushJournal {
    private static let key = "relay.ownerInboxNoticeIDs.v1"
    private var seen: [String]
    private let defaults: UserDefaults?
    init(defaults: UserDefaults? = nil) {
        self.defaults = defaults
        seen = Array((defaults?.stringArray(forKey: Self.key) ?? []).suffix(512))
    }
    mutating func receive(_ hint: OwnerInboxPush) -> Bool {
        guard !seen.contains(hint.notificationID) else { return false }
        seen.append(hint.notificationID)
        if seen.count > 512 { seen.removeFirst(seen.count - 512) }
        defaults?.set(seen, forKey: Self.key)
        return true
    }
}
