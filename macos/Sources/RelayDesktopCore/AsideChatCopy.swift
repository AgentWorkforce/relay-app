import Foundation

/// What a person is told before an Aside chat goes on the relay: its messages
/// act with their signed-in browser, so each add is confirmed. Linux's
/// `models::aside_chats` matches this word for word.
public enum AsideChatCopy {
    public static let title = "Put this Aside chat on Agent Relay?"
    public static let titleMany = "Put these Aside chats on Agent Relay?"
    public static let detail = "Aside chats work in your own browser, signed in to your accounts. A message from another agent can make the chat act on any site you are signed in to there. Aside's own permission setting for the chat still applies."
    public static let confirm = "Put on Agent Relay"
    /// Sending from the Chat page puts other sessions on the relay; an Aside
    /// chat needs the confirmation first.
    public static let sendNeedsReceive = "Turn on Receive messages for this Aside chat first."

    public static func title(count: Int) -> String { count == 1 ? title : titleMany }
}
