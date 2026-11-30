import Foundation

/// The order of the Messages list (direct conversations).
///
/// Unread conversations come first. The rule is a stable partition of the
/// order it is given, which is the server's most-recent-first order: inside
/// the unread group and inside the read group every row keeps its place
/// relative to the others, ties included, so nothing is re-sorted by time,
/// name or ID here.
///
/// Pinned rows stay above everything else, as before: a pin is the person's
/// own choice and should not move because a message arrived. Unread-first
/// applies inside the pinned group and inside the rest, giving four groups:
/// pinned and unread, pinned and read, unread, read.
enum MessagesListOrder {
    static func unreadFirst<Row>(_ rows: [Row], pinned: (Row) -> Bool = { _ in false },
                                 unread: (Row) -> Bool) -> [Row] {
        // An explicit (group, input index) key: the result does not depend
        // on whether `sort` is stable.
        rows.enumerated()
            .map { (group: (pinned($0.element) ? 0 : 2) + (unread($0.element) ? 0 : 1), index: $0.offset, row: $0.element) }
            .sorted { ($0.group, $0.index) < ($1.group, $1.index) }
            .map(\.row)
    }
}

extension RelayClient {
    /// The Messages list in its order: `pinned` conversations first, then the
    /// rest, each with its unread conversations (`unreadConversationIDs`)
    /// first, otherwise in the order of `conversations`.
    func messagesOrdered(_ conversations: [RelayAgent], pinned: Set<String>) -> [RelayAgent] {
        MessagesListOrder.unreadFirst(conversations, pinned: { pinned.contains($0.id) },
                                      unread: { unreadConversationIDs.contains($0.id) })
    }
}
