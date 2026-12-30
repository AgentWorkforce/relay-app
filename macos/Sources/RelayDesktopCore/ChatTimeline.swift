import Foundation

/// The uploaded session of an agent on another computer, as its Chat
/// conversation: the newest part of it as Cloud holds it, merged by time
/// with your direct messages with the agent. GTK's `models/chat/uploaded.rs`
/// does the same.
public struct ChatTimeline: Equatable, Sendable {
    public enum Item: Equatable, Identifiable, Sendable {
        case message(DirectMessage)
        /// Entries of the session with no direct message between them.
        case session([LocalTranscriptEntry])

        public var id: String {
            switch self {
            case .message(let message): return "dm:\(message.id)"
            case .session(let entries): return "session:\(entries.first?.id ?? "")"
            }
        }
    }

    /// Where an uploaded session has an image: it is not drawn, since what
    /// the session has is a path on that computer.
    public static let imageElsewhere = "[Image on the other computer]"
    public static let earlierNote = "Earlier parts of this session aren’t shown here."
    /// What someone typed to an agent that is not yours is not marked as you.
    public static let theirUser = "User"

    /// Under the conversation when the agent's session cannot be read, and why.
    public static func failure(_ reason: String) -> String {
        "Couldn’t read this agent’s session. \(reason)"
    }

    /// The most entries kept of one session: a page, and what was shown
    /// before it moved on.
    private static let kept = 2_000
    /// How far apart a direct message and the session's copy of it can be:
    /// the agent may read it minutes after it was sent.
    private static let sameMessageMs: Int64 = 600_000

    /// The part of the session read so far, oldest first.
    public private(set) var entries: [LocalTranscriptEntry] = []
    /// Whether the session has events before the ones here.
    public private(set) var hasEarlier = false

    public init() {}

    /// Takes the session's newest page, newest first. What was read before
    /// stays above it only when the two meet, so a gap is never shown as if
    /// nothing were missing.
    public mutating func replace(_ page: CloudTranscriptPage) {
        // Cloud records a tool call twice, as the call and as assistant
        // text with the same words: the text goes.
        let calls = Set(page.entries.filter { $0.kind == "tool_use" }.map(\.text))
        let newest = page.entries.reversed()
            .filter { $0.kind != "text" || $0.role != "assistant" || !calls.contains($0.text) }
            .map(Self.withoutImages)
        hasEarlier = page.nextCursor != nil
        var held: ArraySlice<LocalTranscriptEntry> = []
        if hasEarlier, let oldest = newest.first, let meets = entries.firstIndex(where: { $0.id == oldest.id }) {
            held = entries[..<meets]
        }
        entries = Array((held + newest).suffix(Self.kept))
    }

    /// Forgets the session, as when Cloud no longer lets you read it.
    public mutating func clear() { self = ChatTimeline() }

    /// The session merged by time with your direct messages, oldest first.
    /// One the session also shows appears once, where the agent got it.
    public func items(with messages: [DirectMessage]) -> [Item] {
        let copied = copies(of: messages)
        var items: [Item] = []
        var next = entries.startIndex
        var latest: Int64 = 0
        func takeSession(until end: Int) {
            guard end > next else { return }
            items.append(.session(Array(entries[next..<end])))
            next = end
        }
        for message in messages where !PendingMessages.isPending(message) {
            // One with no time belongs after the message before it.
            latest = max(latest, Self.milliseconds(message))
            guard !copied.contains(message.id) else { continue }
            var end = next
            while end < entries.endIndex, entries[end].timestampMs <= latest { end += 1 }
            takeSession(until: end)
            items.append(.message(message))
        }
        takeSession(until: entries.endIndex)
        return items + messages.filter(PendingMessages.isPending).map(Item.message)
    }

    /// The ids of your messages that the session shows as turns, each
    /// matched with a turn of its own. What the agent sent is in its folded
    /// tool work, so its messages stay.
    private func copies(of messages: [DirectMessage]) -> Set<String> {
        // A shortened copy does not stand in for the message.
        var turns = entries.filter { $0.role == "user" && $0.kind == "text" && !$0.truncated }.map { entry in
            let relayed = ChatRelayMessage(entry.text, throughRelay: false)
            return (messageID: relayed?.messageID, at: entry.timestampMs,
                    body: (relayed?.body ?? entry.text).trimmingCharacters(in: .whitespacesAndNewlines))
        }
        var found = Set<String>()
        for message in messages where message.mine && !PendingMessages.isPending(message) {
            let body = message.text.trimmingCharacters(in: .whitespacesAndNewlines)
            let sent = Self.milliseconds(message)
            let match = turns.firstIndex { turn in
                // The relay's id tells it from the same words sent again. The
                // words count too: that computer wrote the copy, and files
                // add lines to it.
                if let id = turn.messageID { return id == message.id && turn.body.hasPrefix(body) }
                return turn.body == body && abs(turn.at - sent) <= Self.sameMessageMs
            }
            if let match {
                turns.remove(at: match)
                found.insert(message.id)
            }
        }
        return found
    }

    /// `entry` with `imageElsewhere` where it has an image or, in a turn sent
    /// to the agent, a line recording a pasted one.
    private static func withoutImages(_ entry: LocalTranscriptEntry) -> LocalTranscriptEntry {
        var text = entry.text
        if entry.imagePath != nil {
            text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            text += (text.isEmpty ? "" : "\n\n") + imageElsewhere
        }
        if entry.role == "user", entry.kind == "text" {
            text = text.replacingOccurrences(of: #"\[Image: source: [^\]]*\]"#, with: imageElsewhere, options: .regularExpression)
        }
        return LocalTranscriptEntry(id: entry.id, kind: entry.kind, role: entry.role, text: text,
                                    timestampMs: entry.timestampMs, truncated: entry.truncated)
    }

    private static func milliseconds(_ message: DirectMessage) -> Int64 {
        message.createdAt.flatMap(TaskTreeOutline.parse).map { Int64(($0.timeIntervalSince1970 * 1_000).rounded()) } ?? 0
    }
}
