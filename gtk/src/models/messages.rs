//! What the composer says about a recipient and a message sent to it. The
//! message's state is what Relaycast holds for it (`roster.get` with its
//! id); the recipient's liveness is only a hint shown beside it.

use super::time::relative_ms;
use agent_relay_node::relay::contract::agents::LocalSession;
use agent_relay_node::relay::contract::directory::{Recipient, RecipientParams};
use agent_relay_node::relay::people::{Liveness, MessageState};
use agent_relay_node::relay::store::SessionKind;

/// How a delivery note reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryTone {
    Delivered,
    Waiting,
    Failed,
    Unknown,
}

/// The note after a send. `recipient` is the latest lookup, for why a
/// message is queued.
pub fn delivery_note(
    state: Option<MessageState>,
    recipient: Option<&Recipient>,
) -> (&'static str, DeliveryTone) {
    match state {
        None => ("Sent — delivery unknown", DeliveryTone::Unknown),
        Some(MessageState::Queued) if offline(recipient) => {
            ("Queued — agent not running", DeliveryTone::Waiting)
        }
        Some(MessageState::Queued) => (
            "Queued — not yet handed to the agent",
            DeliveryTone::Waiting,
        ),
        Some(MessageState::Delivered) => ("Delivered", DeliveryTone::Delivered),
        Some(MessageState::PickedUp) => (
            "No longer queued — delivery unconfirmed",
            DeliveryTone::Unknown,
        ),
        Some(MessageState::HeldForApproval) => {
            ("Held for approval in Claude Code", DeliveryTone::Waiting)
        }
        Some(MessageState::NoSuchAgent) => ("No such agent", DeliveryTone::Failed),
    }
}

/// Why the composer of a session that refuses your messages is off.
pub const OWNER_INPUT_REFUSED: &str =
    "GitHub Copilot chats don’t take your messages through Agent Relay. Type in the Copilot chat itself; other agents can still message it.";
/// The note after a send such a session refused.
pub const OWNER_INPUT_REFUSED_NOTE: &str =
    "Refused — GitHub Copilot chats don’t take your messages through Agent Relay";

/// Whether a session of `kind` refuses what you type to it through Agent
/// Relay. The core gives no per-message or per-session refusal through
/// the contract: a refused send reads as `picked_up`, like any message
/// Relaycast no longer holds. A Copilot chat is never spawned by the core,
/// so it refuses every message of yours (`Native owner input is
/// unsupported for this session.`); agents still reach it through its
/// hooks. Every other kind keeps its notes.
pub fn refuses_owner_input(kind: SessionKind) -> bool {
    kind == SessionKind::Copilot
}

/// Whether `endpoint` is the relay address of a session on this computer
/// that refuses your messages.
pub fn refuses_owner_input_at(sessions: &[LocalSession], endpoint: &str) -> bool {
    let endpoint = endpoint.trim();
    let endpoint = endpoint.strip_prefix('@').unwrap_or(endpoint);
    sessions.iter().any(|session| {
        refuses_owner_input(session.target.kind)
            && session
                .registration
                .as_ref()
                .is_some_and(|registration| registration.address == endpoint)
    })
}

/// The note after a send to a session: `delivery_note`, except that a
/// message Relaycast no longer holds was refused when the session refuses
/// your messages.
pub fn session_delivery_note(
    state: Option<MessageState>,
    recipient: Option<&Recipient>,
    refuses_owner_input: bool,
) -> (&'static str, DeliveryTone) {
    match state {
        Some(MessageState::PickedUp) if refuses_owner_input => {
            (OWNER_INPUT_REFUSED_NOTE, DeliveryTone::Failed)
        }
        _ => delivery_note(state, recipient),
    }
}

fn offline(recipient: Option<&Recipient>) -> bool {
    recipient
        .and_then(|recipient| recipient.agent.as_ref())
        .is_some_and(|agent| agent.liveness == Liveness::Offline)
}

/// Whether a message to `recipient` would wait for an agent that is not
/// running.
pub fn queues(recipient: Option<&Recipient>) -> bool {
    recipient.is_some_and(|recipient| recipient.known) && offline(recipient)
}

/// The inline warning before a send. Nothing when the roster of the
/// workspace messages go to cannot be read.
pub fn recipient_warning(recipient: &Recipient) -> Option<String> {
    if !recipient.known {
        return None;
    }
    match &recipient.agent {
        None => Some("No agent has this name or address.".to_string()),
        Some(agent) if agent.liveness == Liveness::Offline => Some(format!(
            "@{} is not running right now. Queue anyway?",
            agent.name
        )),
        Some(_) => None,
    }
}

/// Whether a reply is expected, and when the recipient was last seen.
pub fn reply_note(recipient: &Recipient, now_ms: i64) -> Option<String> {
    if !recipient.known {
        return None;
    }
    let Some(agent) = &recipient.agent else {
        return Some("No such agent — no reply is expected.".to_string());
    };
    let seen = match agent.last_seen_ms.filter(|seen| *seen > 0) {
        Some(seen) => format!(", last seen {}", relative_ms(Some(seen), now_ms)),
        None => String::new(),
    };
    Some(match agent.liveness {
        Liveness::Live => format!("Running{seen} — a reply can come any time."),
        Liveness::Idle => format!("Idle{seen} — it replies when it picks the message up."),
        Liveness::Offline => format!("Not running{seen} — no reply until it runs again."),
    })
}

/// How a conversation is titled: an exact `agent@machine` as is, a name as
/// `@name`.
pub fn endpoint_label(raw: &str) -> String {
    let value = raw.trim();
    if value.starts_with('@') || !value.contains('@') {
        format!("@{}", value.trim_start_matches('@'))
    } else {
        value.to_string()
    }
}

/// `roster.get`'s and `messages.send`'s recipient: an exact
/// `agent@machine` address, else a name.
pub fn recipient_params(raw: &str) -> RecipientParams {
    let value = raw.trim();
    let value = value.strip_prefix('@').unwrap_or(value).to_string();
    let (to, address) = if value.contains('@') {
        (None, Some(value))
    } else {
        (Some(value), None)
    };
    RecipientParams {
        to,
        address,
        message_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recipient(known: bool, liveness: Option<&str>, last_seen_ms: Option<i64>) -> Recipient {
        let agent = liveness.map(|liveness| {
            json!({"name": "web", "kind": "agent", "where": "other_desktop", "status": "active",
                   "liveness": liveness, "last_seen_ms": last_seen_ms, "description": "", "is_self": false})
        });
        serde_json::from_value(json!({"known": known, "agent": agent, "message": null})).unwrap()
    }

    #[test]
    fn notes_name_what_relaycast_holds() {
        let offline = recipient(true, Some("offline"), None);
        let live = recipient(true, Some("live"), None);
        assert_eq!(
            delivery_note(Some(MessageState::Queued), Some(&offline)),
            ("Queued — agent not running", DeliveryTone::Waiting)
        );
        assert_eq!(
            delivery_note(Some(MessageState::Queued), Some(&live)),
            (
                "Queued — not yet handed to the agent",
                DeliveryTone::Waiting
            )
        );
        assert_eq!(
            delivery_note(Some(MessageState::Queued), None),
            (
                "Queued — not yet handed to the agent",
                DeliveryTone::Waiting
            )
        );
        assert_eq!(
            delivery_note(Some(MessageState::Delivered), Some(&offline)),
            ("Delivered", DeliveryTone::Delivered)
        );
        assert_eq!(
            delivery_note(Some(MessageState::PickedUp), Some(&live)),
            ("No longer queued — delivery unconfirmed", DeliveryTone::Unknown)
        );
        assert_eq!(
            delivery_note(Some(MessageState::HeldForApproval), None),
            ("Held for approval in Claude Code", DeliveryTone::Waiting)
        );
        assert_eq!(
            delivery_note(Some(MessageState::NoSuchAgent), None),
            ("No such agent", DeliveryTone::Failed)
        );
        // Liveness never stands in for a state Relaycast did not report.
        assert_eq!(
            delivery_note(None, Some(&live)),
            ("Sent — delivery unknown", DeliveryTone::Unknown)
        );
    }

    fn local(kind: SessionKind, address: Option<&str>) -> LocalSession {
        use agent_relay_node::relay::contract::agents::SessionRegistration;
        use agent_relay_node::relay::store::Target;
        LocalSession {
            target: Target::new(kind, "s1"),
            title: "Chat".into(),
            project: None,
            directory: None,
            live: true,
            running: Some(true),
            holder: None,
            updated_at_ms: None,
            host: None,
            registration: address.map(|address| SessionRegistration {
                name: address.split('@').next().unwrap_or_default().into(),
                address: address.into(),
                ..SessionRegistration::default()
            }),
            delivery_wait: None,
            suggested_name: "chat".into(),
        }
    }

    #[test]
    fn a_copilot_chat_refuses_what_you_send() {
        let live = recipient(true, Some("live"), None);
        assert!(refuses_owner_input(SessionKind::Copilot));
        assert_eq!(
            session_delivery_note(Some(MessageState::PickedUp), Some(&live), true),
            (OWNER_INPUT_REFUSED_NOTE, DeliveryTone::Failed)
        );
        assert_eq!(
            OWNER_INPUT_REFUSED_NOTE,
            "Refused — GitHub Copilot chats don’t take your messages through Agent Relay"
        );
        // Only the state Relaycast no longer holds reads as refused: a
        // queued or delivered message to it keeps its note.
        assert_eq!(
            session_delivery_note(Some(MessageState::Queued), Some(&live), true),
            (
                "Queued — not yet handed to the agent",
                DeliveryTone::Waiting
            )
        );
        assert_eq!(
            session_delivery_note(Some(MessageState::Delivered), None, true),
            ("Delivered", DeliveryTone::Delivered)
        );
        assert_eq!(
            session_delivery_note(None, None, true),
            ("Sent — delivery unknown", DeliveryTone::Unknown)
        );
        let sessions = [
            local(SessionKind::Copilot, Some("copilot-chat@desk")),
            local(SessionKind::ClaudeTerminal, Some("claude-chat@desk")),
        ];
        assert!(refuses_owner_input_at(&sessions, "copilot-chat@desk"));
        assert!(refuses_owner_input_at(&sessions, " @copilot-chat@desk "));
        assert!(!refuses_owner_input_at(&sessions, "claude-chat@desk"));
        assert!(!refuses_owner_input_at(&sessions, "copilot-chat"));
        assert!(!refuses_owner_input_at(
            &[local(SessionKind::Copilot, None)],
            "copilot-chat@desk"
        ));
    }

    #[test]
    fn every_other_session_keeps_its_notes() {
        // Every kind but Copilot keeps exactly what it said before, with
        // or without the refusal check.
        let offline = recipient(true, Some("offline"), None);
        let live = recipient(true, Some("live"), None);
        for kind in [
            SessionKind::Droid,
            SessionKind::Pi,
            SessionKind::Omp,
            SessionKind::Codex,
            SessionKind::ClaudeTerminal,
            SessionKind::ClaudeCloud,
            SessionKind::Grok,
            SessionKind::GrokOpen,
            SessionKind::OpenCode,
            SessionKind::MuseOpen,
            SessionKind::OpenCodeOpen,
            SessionKind::Devin,
            SessionKind::CursorCli,
            SessionKind::OpenClaw,
            SessionKind::Hermes,
            SessionKind::Antigravity,
        ] {
            let refuses = refuses_owner_input(kind);
            assert!(!refuses, "{kind:?}");
            assert_eq!(
                session_delivery_note(Some(MessageState::PickedUp), Some(&live), refuses),
                (
                    "No longer queued — delivery unconfirmed",
                    DeliveryTone::Unknown
                )
            );
            assert_eq!(
                session_delivery_note(Some(MessageState::Queued), Some(&offline), refuses),
                ("Queued — agent not running", DeliveryTone::Waiting)
            );
            assert_eq!(
                session_delivery_note(Some(MessageState::Queued), Some(&live), refuses),
                (
                    "Queued — not yet handed to the agent",
                    DeliveryTone::Waiting
                )
            );
            for state in [
                None,
                Some(MessageState::Delivered),
                Some(MessageState::HeldForApproval),
                Some(MessageState::NoSuchAgent),
            ] {
                assert_eq!(
                    session_delivery_note(state, Some(&live), refuses),
                    delivery_note(state, Some(&live))
                );
            }
        }
        // `delivery_note` itself never reads a picked-up message as refused.
        assert_eq!(
            delivery_note(Some(MessageState::PickedUp), None),
            (
                "No longer queued — delivery unconfirmed",
                DeliveryTone::Unknown
            )
        );
    }

    #[test]
    fn an_offline_recipient_queues_with_a_warning() {
        let offline = recipient(true, Some("offline"), None);
        assert!(queues(Some(&offline)));
        assert_eq!(
            recipient_warning(&offline).as_deref(),
            Some("@web is not running right now. Queue anyway?")
        );
        for liveness in ["live", "idle"] {
            let running = recipient(true, Some(liveness), None);
            assert!(!queues(Some(&running)));
            assert_eq!(recipient_warning(&running), None);
        }
        let missing = recipient(true, None, None);
        assert!(!queues(Some(&missing)));
        assert!(!queues(None));
        assert_eq!(
            recipient_warning(&missing).as_deref(),
            Some("No agent has this name or address.")
        );
    }

    #[test]
    fn another_workspaces_roster_says_nothing() {
        let unknown = recipient(false, None, None);
        assert!(!queues(Some(&unknown)));
        assert_eq!(recipient_warning(&unknown), None);
        assert_eq!(reply_note(&unknown, 0), None);
    }

    #[test]
    fn reply_notes_follow_liveness() {
        let now = 1_000_000_000;
        let seen = Some(now - 5 * 60_000);
        assert_eq!(
            reply_note(&recipient(true, Some("live"), seen), now).as_deref(),
            Some("Running, last seen 5 minutes ago — a reply can come any time.")
        );
        assert_eq!(
            reply_note(&recipient(true, Some("idle"), None), now).as_deref(),
            Some("Idle — it replies when it picks the message up.")
        );
        assert_eq!(
            reply_note(
                &recipient(true, Some("offline"), Some(now - 3_600_000)),
                now
            )
            .as_deref(),
            Some("Not running, last seen 1 hour ago — no reply until it runs again.")
        );
        assert_eq!(
            reply_note(&recipient(true, None, None), now).as_deref(),
            Some("No such agent — no reply is expected.")
        );
    }

    #[test]
    fn endpoint_labels_and_parameters() {
        assert_eq!(endpoint_label("alice"), "@alice");
        assert_eq!(endpoint_label("@alice"), "@alice");
        assert_eq!(endpoint_label(" alice@laptop "), "alice@laptop");
        let name = recipient_params("@web");
        assert_eq!((name.to.as_deref(), name.address), (Some("web"), None));
        let address = recipient_params(" web@desk ");
        assert_eq!(
            (address.to, address.address.as_deref()),
            (None, Some("web@desk"))
        );
    }
}
