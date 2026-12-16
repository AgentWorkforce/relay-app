import Foundation

/// Group only actual DM roots in this history window. A missing parent
/// (or a conversation identifier from an older transport) cannot hide mail.
public struct DirectThreads {
    public let roots: [DirectMessage]
    public let replies: [String: [DirectMessage]]

    // Mixed history cannot prove a contiguous prefix or a scoped read marker.
    public static func replyLabel(_ count: Int) -> String {
        let noun = count == 1 ? "reply" : "replies"
        return "\(count) \(noun) loaded · Unread status unknown"
    }

    public init(_ messages: [DirectMessage]) {
        let known = Set(messages.filter { $0.threadId == nil || $0.threadId == $0.id }.map(\.id))
        var roots = [DirectMessage]()
        var replies = [String: [DirectMessage]]()
        var seen = Set<String>()
        for message in messages where seen.insert(message.id).inserted {
            if let parent = message.threadId, parent != message.id, known.contains(parent) {
                replies[parent, default: []].append(message)
            } else {
                roots.append(message)
            }
        }
        self.roots = roots
        self.replies = replies
    }
}
