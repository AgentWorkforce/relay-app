//! What a person is told about Aside chats. Their messages act with the
//! person's signed-in browser, so each add is confirmed. The Mac's
//! `AsideChatCopy` is the reference, word for word.

use agent_relay_node::relay::contract::agents::{LocalSession, SettingsValues};
use agent_relay_node::relay::store::SessionKind;

pub const ASIDE_CHAT_TITLE: &str = "Put this Aside chat on Agent Relay?";
pub const ASIDE_CHAT_TITLE_MANY: &str = "Put these Aside chats on Agent Relay?";
pub const ASIDE_CHAT_DETAIL: &str = "Aside chats work in your own browser, signed in to your accounts. A message from another agent can make the chat act on any site you are signed in to there. Aside's own permission setting for the chat still applies.";
pub const ASIDE_CHAT_CONFIRM: &str = "Put on Agent Relay";
/// Sending from the Chat page puts other sessions on the relay; an Aside chat
/// needs the confirmation first.
pub const ASIDE_CHAT_SEND_NEEDS_RECEIVE: &str =
    "Turn on Receive messages for this Aside chat first.";
/// The `aside_open_to_deliver` switch, beside automatic connections.
pub const ASIDE_OPEN_TITLE: &str = "Open Aside to deliver messages";
pub const ASIDE_OPEN_DETAIL: &str = "When Aside is closed, a message from another agent can open the browser on this computer. This applies only to Aside chats with Receive messages on. While this is off, their messages wait until you open Aside. Each computer has its own setting.";
/// Beside a chat on the relay that the core does not find in a running Aside,
/// by that setting.
pub const ASIDE_CLOSED_WAITS: &str =
    "This chat is not open in Aside right now. Messages wait until you open Aside.";
pub const ASIDE_CLOSED_OPENS: &str =
    "This chat is not open in Aside right now. A message can open Aside on this computer.";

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

/// Whether `session` is an Aside chat on the relay that is not in a running
/// Aside. The core reports it as not running, but it has not ended: a message
/// waits for it, or opens Aside.
pub fn aside_chat_closed(session: &LocalSession) -> bool {
    !session.live && session.target.kind == SessionKind::Aside && session.registration.is_some()
}

/// Whether nothing can reach `session` any more.
pub fn session_ended(session: &LocalSession) -> bool {
    session.running == Some(false) && !aside_chat_closed(session)
}

/// What a message does for a closed Aside chat on the relay; `None` for any
/// other session.
pub fn aside_closed_note(
    session: Option<&LocalSession>,
    settings: Option<&SettingsValues>,
) -> Option<&'static str> {
    session.filter(|session| aside_chat_closed(session))?;
    let opens = settings.is_some_and(|settings| settings.aside_open_to_deliver == Some(true));
    Some(if opens {
        ASIDE_CLOSED_OPENS
    } else {
        ASIDE_CLOSED_WAITS
    })
}

/// The "Open Aside to deliver messages" row.
#[derive(Debug, PartialEq, Eq)]
pub struct AsideOpenRow {
    pub on: bool,
    pub detail: &'static str,
    /// There is no Aside browser on this platform; `detail` says so.
    pub unavailable: bool,
}

/// `None` hides the row: an older core reports no such setting and cannot open
/// Aside. `unsupported` is the core's reason there are no Aside chats here.
pub fn aside_open_row(
    settings: Option<&SettingsValues>,
    unsupported: Option<&'static str>,
) -> Option<AsideOpenRow> {
    let on = settings?.aside_open_to_deliver?;
    Some(AsideOpenRow {
        on: on && unsupported.is_none(),
        detail: unsupported.unwrap_or(ASIDE_OPEN_DETAIL),
        unavailable: unsupported.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::aside::Platform;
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
            ("openTitle", ASIDE_OPEN_TITLE),
            ("openDetail", ASIDE_OPEN_DETAIL),
            ("closedWaits", ASIDE_CLOSED_WAITS),
            ("closedOpens", ASIDE_CLOSED_OPENS),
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

    fn settings(opens: serde_json::Value) -> SettingsValues {
        let mut values = json!({"allow_self_registration": true, "auto_activate": false});
        if !opens.is_null() {
            values["aside_open_to_deliver"] = opens;
        }
        serde_json::from_value(values).unwrap()
    }

    #[test]
    fn the_open_row_is_hidden_on_an_older_core_and_unavailable_without_a_browser() {
        assert_eq!(aside_open_row(None, None), None);
        let older = settings(json!(null));
        assert_eq!(aside_open_row(Some(&older), None), None);
        for on in [false, true] {
            let row = aside_open_row(Some(&settings(json!(on))), None).unwrap();
            assert_eq!((row.on, row.unavailable), (on, false));
            assert_eq!(row.detail, ASIDE_OPEN_DETAIL);
        }
        let reason = Platform::Linux.unsupported();
        let row = aside_open_row(Some(&settings(json!(true))), reason).unwrap();
        assert_eq!((row.on, row.unavailable), (false, true));
        assert_eq!(Some(row.detail), reason);
        assert_eq!(Platform::MacOs.unsupported(), None);
        assert_eq!(Platform::Windows.unsupported(), None);
    }

    #[test]
    fn a_closed_aside_chat_has_not_ended_and_says_what_a_message_does() {
        let session = |kind: &str, live: bool, on_relay: bool| -> LocalSession {
            let registration =
                json!({"name": "a", "address": "a@desk", "added_by_session": false, "push": null});
            serde_json::from_value(json!({
                "target": {"kind": kind, "id": "chat-1"}, "title": "Aside chat",
                "directory": null, "updated_at_ms": 0, "live": live, "running": live,
                "suggested_name": "aside-chat",
                "registration": if on_relay { registration } else { json!(null) },
            }))
            .unwrap()
        };
        let closed = session("aside", false, true);
        assert!(!session_ended(&closed));
        for (opens, note) in [
            (json!(null), ASIDE_CLOSED_WAITS),
            (json!(false), ASIDE_CLOSED_WAITS),
            (json!(true), ASIDE_CLOSED_OPENS),
        ] {
            let values = settings(opens);
            assert_eq!(aside_closed_note(Some(&closed), Some(&values)), Some(note));
        }
        assert_eq!(
            aside_closed_note(Some(&closed), None),
            Some(ASIDE_CLOSED_WAITS)
        );
        let on = settings(json!(true));
        for (other, ended) in [
            (session("aside", true, true), false),
            (session("aside", false, false), true),
            (session("codex", false, true), true),
        ] {
            assert_eq!(aside_closed_note(Some(&other), Some(&on)), None);
            assert_eq!(session_ended(&other), ended);
        }
        assert_eq!(aside_closed_note(None, Some(&on)), None);
    }
}
