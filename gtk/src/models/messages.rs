//! What the composer says about a recipient and a message sent to it. The
//! message's state is what Relaycast holds for it (`roster.get` with its
//! id); the recipient's liveness is only a hint shown beside it. Neither
//! host handoff nor pickup proves native input acceptance or explicit read.

use super::time::relative_ms;
use agent_relay_node::relay::contract::directory::{Recipient, RecipientParams};
use agent_relay_node::relay::people::{Liveness, MessageState};

/// How a delivery note reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryTone {
    Delivered,
    Waiting,
    Failed,
    Unknown,
}

/// Keep the best evidence for one message when a delayed roster read reports
/// an earlier stage. The caller must first match the message ID.
pub fn advanced_state(
    previous: Option<MessageState>,
    observed: Option<MessageState>,
) -> Option<MessageState> {
    let Some(observed) = observed else { return previous };
    // A later name lookup can miss after a recipient rename. It says
    // nothing about the already-sent message's immutable recipient.
    if observed == MessageState::NoSuchAgent {
        return previous;
    }
    let Some(previous) = previous else { return Some(observed) };
    if previous == MessageState::NoSuchAgent { return Some(previous); }
    // Core overlays Claude's temporary approval hold on picked_up and
    // clears it back to picked_up after approval. The old contract has
    // no revision with which to order those two observations.
    if previous == MessageState::PickedUp && observed == MessageState::HeldForApproval {
        return Some(observed);
    }
    let rank = |state| match state {
        MessageState::Queued => 0,
        MessageState::Delivered => 1,
        MessageState::HeldForApproval => 2,
        MessageState::PickedUp => 3,
        MessageState::NoSuchAgent => 4,
    };
    Some(if rank(observed) >= rank(previous) { observed } else { previous })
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
            ("Queued — recipient last reported offline", DeliveryTone::Waiting)
        }
        Some(MessageState::Queued) => (
            "Queued — not yet handed to the agent",
            DeliveryTone::Waiting,
        ),
        Some(MessageState::Delivered) => (
            "Handed to recipient host — input acceptance unknown",
            DeliveryTone::Waiting,
        ),
        Some(MessageState::PickedUp) => (
            "No longer pending—read unknown",
            DeliveryTone::Unknown,
        ),
        Some(MessageState::HeldForApproval) => {
            ("Held for approval in Claude Code", DeliveryTone::Waiting)
        }
        Some(MessageState::NoSuchAgent) => ("No such agent", DeliveryTone::Failed),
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
            "@{} was last reported offline. Queue anyway?",
            agent.name
        )),
        Some(_) => None,
    }
}

/// Whether a reply is expected, and when the recipient was last seen.
pub fn reply_note(recipient: &Recipient, sent_message: bool, now_ms: i64) -> Option<String> {
    if !recipient.known {
        return None;
    }
    let Some(agent) = &recipient.agent else {
        return Some(if sent_message {
            "Recipient lookup changed — reply status unknown."
        } else {
            "No such agent — no reply is expected."
        }.to_string());
    };
    let seen = match agent.last_seen_ms.filter(|seen| *seen > 0) {
        Some(seen) => format!(", last seen {}", relative_ms(Some(seen), now_ms)),
        None => String::new(),
    };
    Some(match agent.liveness {
        Liveness::Live => format!("Relay sees agent{seen} — harness readiness unknown."),
        Liveness::Idle => format!("Relay sees idle agent{seen} — harness readiness unknown."),
        Liveness::Offline => format!("Recipient last reported offline{seen} — reply timing unknown."),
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
            ("Queued — recipient last reported offline", DeliveryTone::Waiting)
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
            (
                "Handed to recipient host — input acceptance unknown",
                DeliveryTone::Waiting
            )
        );
        assert_eq!(
            delivery_note(Some(MessageState::PickedUp), Some(&live)),
            ("No longer pending—read unknown", DeliveryTone::Unknown)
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

    #[test]
    fn delayed_or_duplicate_roster_reads_do_not_regress_one_message() {
        use MessageState::*;
        assert_eq!(advanced_state(None, Some(Queued)), Some(Queued));
        assert_eq!(advanced_state(None, Some(NoSuchAgent)), None);
        assert_eq!(advanced_state(Some(Queued), Some(Delivered)), Some(Delivered));
        assert_eq!(advanced_state(Some(Delivered), Some(Queued)), Some(Delivered));
        assert_eq!(advanced_state(Some(HeldForApproval), Some(Delivered)), Some(HeldForApproval));
        assert_eq!(advanced_state(Some(PickedUp), Some(HeldForApproval)), Some(HeldForApproval));
        assert_eq!(advanced_state(Some(HeldForApproval), Some(PickedUp)), Some(PickedUp));
        assert_eq!(advanced_state(Some(PickedUp), Some(PickedUp)), Some(PickedUp));
        assert_eq!(advanced_state(Some(PickedUp), None), Some(PickedUp));
        assert_eq!(advanced_state(Some(Queued), Some(NoSuchAgent)), Some(Queued));
    }

    #[test]
    fn an_offline_recipient_queues_with_a_warning() {
        let offline = recipient(true, Some("offline"), None);
        assert!(queues(Some(&offline)));
        assert_eq!(
            recipient_warning(&offline).as_deref(),
            Some("@web was last reported offline. Queue anyway?")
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
        assert_eq!(reply_note(&unknown, false, 0), None);
    }

    #[test]
    fn reply_notes_follow_liveness() {
        let now = 1_000_000_000;
        let seen = Some(now - 5 * 60_000);
        assert_eq!(
            reply_note(&recipient(true, Some("live"), seen), false, now).as_deref(),
            Some("Relay sees agent, last seen 5 minutes ago — harness readiness unknown.")
        );
        assert_eq!(
            reply_note(&recipient(true, Some("idle"), None), false, now).as_deref(),
            Some("Relay sees idle agent — harness readiness unknown.")
        );
        assert_eq!(
            reply_note(
                &recipient(true, Some("offline"), Some(now - 3_600_000)),
                false,
                now
            )
            .as_deref(),
            Some("Recipient last reported offline, last seen 1 hour ago — reply timing unknown.")
        );
        assert_eq!(
            reply_note(&recipient(true, None, None), false, now).as_deref(),
            Some("No such agent — no reply is expected.")
        );
        assert_eq!(
            reply_note(&recipient(true, None, None), true, now).as_deref(),
            Some("Recipient lookup changed — reply status unknown.")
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
