//! What a person is told before an Aside chat goes on the relay: its messages
//! act with their signed-in browser, so each add is confirmed. The Mac's
//! `AsideChatCopy` is the reference, word for word.

use agent_relay_node::relay::contract::agents::LocalSession;
use agent_relay_node::relay::store::SessionKind;

pub const ASIDE_CHAT_TITLE: &str = "Put this Aside chat on Agent Relay?";
pub const ASIDE_CHAT_TITLE_MANY: &str = "Put these Aside chats on Agent Relay?";
pub const ASIDE_CHAT_DETAIL: &str = "Aside chats work in your own browser, signed in to your accounts. A message from another agent can make the chat act on any site you are signed in to there. Aside's own permission setting for the chat still applies.";
pub const ASIDE_CHAT_CONFIRM: &str = "Put on Agent Relay";
/// Sending from the Chat page puts other sessions on the relay; an Aside chat
/// needs the confirmation first.
pub const ASIDE_CHAT_SEND_NEEDS_RECEIVE: &str =
    "Turn on Receive messages for this Aside chat first.";

pub fn aside_chat_title(count: usize) -> &'static str {
    if count == 1 {
        ASIDE_CHAT_TITLE
    } else {
        ASIDE_CHAT_TITLE_MANY
    }
}

/// Whether putting `session` on the relay needs the person's confirmation.
pub fn asks_before_joining(session: &LocalSession) -> bool {
    session.target.kind == SessionKind::Aside && session.registration.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aside_chat_wording_matches_the_mac() {
        let mac = include_str!("../../../macos/Sources/RelayDesktopCore/AsideChatCopy.swift");
        for (name, text) in [
            ("title", ASIDE_CHAT_TITLE),
            ("titleMany", ASIDE_CHAT_TITLE_MANY),
            ("detail", ASIDE_CHAT_DETAIL),
            ("confirm", ASIDE_CHAT_CONFIRM),
            ("sendNeedsReceive", ASIDE_CHAT_SEND_NEEDS_RECEIVE),
        ] {
            let line = format!("public static let {name} = \"{text}\"");
            assert!(mac.contains(&line), "{name} differs from the Mac");
        }
        assert_eq!(aside_chat_title(1), ASIDE_CHAT_TITLE);
        assert_eq!(aside_chat_title(2), ASIDE_CHAT_TITLE_MANY);
    }

    #[test]
    fn only_an_aside_chat_that_is_off_the_relay_asks() {
        let session = |kind: &str, registration: serde_json::Value| -> LocalSession {
            serde_json::from_value(json!({
                "target": {"kind": kind, "id": "chat-1"}, "title": "Aside chat",
                "directory": null, "updated_at_ms": 0, "live": true, "running": true,
                "suggested_name": "aside-chat", "registration": registration,
            }))
            .unwrap()
        };
        let on = json!({"name": "a", "address": "a@desk", "added_by_session": false, "push": null});
        assert!(asks_before_joining(&session("aside", json!(null))));
        assert!(!asks_before_joining(&session("aside", on)));
        assert!(!asks_before_joining(&session("codex", json!(null))));
    }
}
