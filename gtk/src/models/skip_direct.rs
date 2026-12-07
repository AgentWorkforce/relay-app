//! Home's conversation with Skip: the signed-in person's direct messages
//! with the Skip lead on Agent Relay, the same conversation Skip and the
//! person's other devices show. History is the relay's (`messages.history`),
//! so it survives restarts; sends are `messages.send` as the person.
//!
//! Besides the history last read, this keeps only what the relay does not
//! list yet: a message on its way, one the relay took under an id its
//! history does not list yet, and one whose send was lost on the way, which
//! may have arrived. A lost send has no id to match, so it stays until the
//! person dismisses it or sends it again by hand: a message with the same
//! text could be another one, sent from another device. All of it belongs to the
//! person, workspace and site it was read or sent for; another one starts
//! empty. The Mac's `SkipDirect` (`RelayDesktopCore/SkipDirect.swift`) keeps
//! the same, rule for rule.

use agent_relay_node::relay::contract::directory::{MarkReadParams, MessagingOwner};
use agent_relay_node::relay::messaging::DirectMessage;
use std::collections::HashSet;

/// The Skip lead's stable name on the relay: Skip.app messages the same
/// name, so both show one conversation.
pub const SKIP_DIRECT_ENDPOINT: &str = "skip";

/// Whether a failed send certainly never reached the relay: the core or
/// Relaycast refused it as made, or the core refused it as meant for an
/// account no longer signed in (`conflict`, before reaching Relaycast).
/// Anything else (the core went away, a timeout, Relaycast failing on its
/// side) may have delivered it.
pub fn skip_direct_never_sent(kind: &str) -> bool {
    [
        "parse_error",
        "invalid_request",
        "method_not_found",
        "invalid_params",
        "bridge_version_mismatch",
        "rate_limited",
        "handshake_required",
        "not_signed_in",
        "refused",
        "relaycast_refused",
        "unauthorized",
        "plan_limit_exceeded",
        "not_found",
        "conflict",
    ]
    .contains(&kind)
}

/// `text` put back into a composer holding `draft`: on its own in an empty
/// one, else before what is there, so neither is lost. The Mac's
/// `SkipDirect.restored`.
pub fn skip_direct_restored(text: &str, draft: &str) -> String {
    let kept = draft.trim();
    if kept.is_empty() {
        text.to_string()
    } else {
        format!("{text} {kept}")
    }
}

/// Whether Skip's replies may be marked read now: only when the person can
/// see them, Home shown in the window in front, on a core that marks.
pub fn skip_direct_marks_read(window_active: bool, home_shown: bool, core_marks: bool) -> bool {
    window_active && home_shown && core_marks
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipDirectState {
    /// The relay lists it.
    Listed,
    /// Sent, and not answered yet.
    Sending,
    /// The relay took it; its history does not list it yet.
    Sent,
    /// The send was lost on the way: it may have reached Skip.
    Unconfirmed,
}

/// One message as Home shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkipDirectLine {
    pub id: String,
    pub text: String,
    pub mine: bool,
    pub state: SkipDirectState,
    /// For a send the relay does not list yet, its token.
    pub token: Option<u64>,
}

/// A send of the person's that the relay does not list yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkipOutgoing {
    pub token: u64,
    pub text: String,
    pub state: SkipDirectState,
    pub message_id: Option<String>,
}

/// What became of a send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipSendOutcome {
    /// The relay took it, under this id when it said. Without an id it is
    /// not kept: the relay has it, and its history shows it.
    Sent(Option<String>),
    /// It certainly never reached the relay: the text goes back to the
    /// composer.
    Rejected,
    /// It may have reached the relay: kept, marked as not confirmed, until
    /// the person dismisses it or sends it again by hand; a read never
    /// settles it. Never sent again on its own.
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct SkipDirectData {
    /// Whose conversation this is: `site|person|workspace`.
    pub owner: String,
    /// The history last read, oldest first; `None` until a read answers.
    pub messages: Option<Vec<DirectMessage>>,
    pub loading: bool,
    /// A read finished while another was running: read once more.
    pub pending: bool,
    /// Why the last read failed.
    pub read_error: Option<String>,
    /// Why the last send was refused.
    pub send_error: Option<String>,
    pub outgoing: Vec<SkipOutgoing>,
    /// The newest of Skip's messages marked read from here.
    pub marked_read: Option<String>,
    tokens: u64,
}

impl SkipDirectData {
    /// Starts over for another person, workspace or site; true when it did.
    /// An answer to a read or send from before is then dropped (`owner`
    /// differs).
    pub fn follow(&mut self, owner: &str) -> bool {
        if self.owner == owner {
            return false;
        }
        // Tokens are never reused, even for an owner signed in again: a
        // late answer to a send from before (A, then B, then A again) never
        // settles a send made since.
        *self = SkipDirectData {
            owner: owner.to_string(),
            tokens: self.tokens,
            ..Default::default()
        };
        true
    }

    pub fn sending(&self) -> bool {
        self.outgoing
            .iter()
            .any(|send| send.state == SkipDirectState::Sending)
    }

    /// Starts sending `text` once the history has been read: its token, or
    /// `None` when there is nothing to send, the history has not been read,
    /// or a send is still on its way.
    pub fn begin(&mut self, text: &str) -> Option<u64> {
        let body = text.trim();
        if self.messages.is_none() || body.is_empty() || self.sending() {
            return None;
        }
        self.tokens += 1;
        self.send_error = None;
        self.outgoing.push(SkipOutgoing {
            token: self.tokens,
            text: body.to_string(),
            state: SkipDirectState::Sending,
            message_id: None,
        });
        Some(self.tokens)
    }

    /// The send `token` for `owner` was answered. Returns the text to put
    /// back in the composer, for a send that was refused.
    pub fn answered(
        &mut self,
        token: u64,
        owner: &str,
        outcome: SkipSendOutcome,
    ) -> Option<String> {
        if owner != self.owner {
            return None;
        }
        let index = self.outgoing.iter().position(|send| send.token == token)?;
        match outcome {
            SkipSendOutcome::Sent(Some(id)) => {
                self.outgoing[index].state = SkipDirectState::Sent;
                self.outgoing[index].message_id = Some(id);
            }
            SkipSendOutcome::Sent(None) => {
                self.outgoing.remove(index);
            }
            SkipSendOutcome::Rejected => return Some(self.outgoing.remove(index).text),
            SkipSendOutcome::Unknown => self.outgoing[index].state = SkipDirectState::Unconfirmed,
        }
        None
    }

    /// A history read for `owner` answered. A send the relay took is no
    /// longer kept once its id is listed; a lost send is never settled by a
    /// read.
    pub fn read(&mut self, owner: &str, result: Result<Vec<DirectMessage>, String>) {
        if owner != self.owner {
            return;
        }
        let listed = match result {
            Ok(listed) => listed,
            Err(error) => {
                self.read_error = Some(error);
                return;
            }
        };
        self.read_error = None;
        let ids: HashSet<&str> = listed.iter().map(|message| message.id.as_str()).collect();
        self.outgoing.retain(|send| {
            send.message_id
                .as_deref()
                .is_none_or(|id| !ids.contains(id))
        });
        self.messages = Some(listed);
    }

    /// The person chose to send a lost message again, or to dismiss it: it
    /// leaves the conversation, and its text is returned for the composer.
    pub fn retract(&mut self, token: u64) -> Option<String> {
        let index = self
            .outgoing
            .iter()
            .position(|send| send.token == token && send.state == SkipDirectState::Unconfirmed)?;
        Some(self.outgoing.remove(index).text)
    }

    /// The history and then what it does not list yet, oldest first.
    pub fn lines(&self) -> Vec<SkipDirectLine> {
        let listed = self
            .messages
            .iter()
            .flatten()
            .map(|message| SkipDirectLine {
                id: message.id.clone(),
                text: message.text.clone(),
                mine: message.mine,
                state: SkipDirectState::Listed,
                token: None,
            });
        let outgoing = self.outgoing.iter().map(|send| SkipDirectLine {
            id: format!("outgoing-{}", send.token),
            text: send.text.clone(),
            mine: true,
            state: send.state,
            token: Some(send.token),
        });
        listed.chain(outgoing).collect()
    }

    /// Whether the person's message is the last one listed: Skip has not
    /// answered it yet.
    pub fn awaiting_reply(&self) -> bool {
        self.messages
            .as_ref()
            .and_then(|listed| listed.last())
            .is_some_and(|message| message.mine)
    }

    /// What marks Skip's newest reply read, for `expect`, noting it as
    /// marked: `None` when there is nothing new to mark.
    pub fn mark_read(&mut self, expect: MessagingOwner) -> Option<MarkReadParams> {
        let newest = self.unmarked_newest()?;
        self.marked_read = Some(newest.clone());
        Some(MarkReadParams {
            message_id: newest,
            expect: Some(expect),
        })
    }

    /// The newest of Skip's messages, when it has not been marked read from
    /// here yet. Relaycast's message ids are increasing integers in decimal.
    pub fn unmarked_newest(&self) -> Option<String> {
        let newest = self
            .messages
            .as_ref()?
            .iter()
            .filter(|message| !message.mine)
            .map(|message| message.id.clone())
            .max_by(|a, b| (a.len(), a).cmp(&(b.len(), b)))?;
        (self.marked_read.as_ref() != Some(&newest)).then_some(newest)
    }
}

#[cfg(test)]
mod tests;
