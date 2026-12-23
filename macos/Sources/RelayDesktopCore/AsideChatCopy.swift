import Foundation

/// What a person is told about Aside chats. Their messages act with the
/// person's signed-in browser, so each add is confirmed. Linux's
/// `models::aside_chats` matches this word for word.
public enum AsideChatCopy {
    public static let title = "Put this Aside chat on Agent Relay?"
    public static let titleMany = "Put these Aside chats on Agent Relay?"
    public static let detail = "Aside chats work in your own browser, signed in to your accounts. A message from another agent can make the chat act on any site you are signed in to there. Aside's own permission setting for the chat still applies."
    public static let confirm = "Put on Agent Relay"
    /// Sending from the Chat page puts other sessions on the relay; an Aside
    /// chat needs the confirmation first.
    public static let sendNeedsReceive = "Turn on Receive messages for this Aside chat first."

    /// The `aside_open_to_deliver` switch, beside automatic connections.
    public static let openTitle = "Open Aside to deliver messages"
    public static let openDetail = "When Aside is closed, a message from another agent can open the browser on this computer. This applies only to Aside chats with Receive messages on. While this is off, their messages wait until you open Aside. Each computer has its own setting."
    /// Beside a chat on the relay that the core does not find in a running
    /// Aside, by that setting.
    public static let closedWaits = "This chat is not open in Aside right now. Messages wait until you open Aside."
    public static let closedOpens = "This chat is not open in Aside right now. A message can open Aside on this computer."

    public static func title(count: Int) -> String { count == 1 ? title : titleMany }
}
