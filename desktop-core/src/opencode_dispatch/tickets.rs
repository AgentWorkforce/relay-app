//! The tickets Core issued for OpenCode calls, each waiting for the helper's
//! matching `tools/call`. A ticket is local, random and single-use: it only
//! says which OpenCode session a call of exactly this tool with these
//! arguments, from under this exact OpenCode process, belongs to.
use agent_relay_node::relay::process::ProcessInfo;
use agent_relay_node::relay::store::Target;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a ticket waits for its call. OpenCode sends the call right
/// after its plugin hook returns, unless the person has to approve it first.
pub(crate) const LIFETIME: Duration = Duration::from_secs(300);
/// How many tickets may wait at once, across every chat.
pub(crate) const CAPACITY: usize = 256;
/// What every ticket starts with.
pub(crate) const PREFIX: &str = "oct_";

/// One issued ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ticket {
    /// The OpenCode process the session was proven under, which must also
    /// be the helper's parent.
    pub holder: ProcessInfo,
    /// The OpenCode session.
    pub target: Target,
    /// The hosted MCP tool, without OpenCode's server prefix.
    pub tool: String,
    /// SHA-256 of the call's canonical arguments without the ticket field.
    pub args: [u8; 32],
    /// The identity sync generation it was issued under.
    pub generation: u64,
}

/// SHA-256 of `canonical` arguments.
pub(crate) fn digest(canonical: &str) -> [u8; 32] {
    Sha256::digest(canonical.as_bytes()).into()
}

/// Whether `ticket` has the shape of one this store issues.
pub(crate) fn well_formed(ticket: &str) -> bool {
    ticket.len() == PREFIX.len() + 43
        && ticket.starts_with(PREFIX)
        && ticket[PREFIX.len()..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The waiting tickets.
#[derive(Default)]
pub struct Tickets(Mutex<HashMap<String, (Instant, Ticket)>>);

impl Tickets {
    /// Keeps `ticket` until its call comes or it expires, and returns its id.
    pub(crate) fn issue(&self, ticket: Ticket, now: Instant) -> Result<String, &'static str> {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).map_err(|_| "intent_unavailable")?;
        let id = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|_, (at, _)| now.saturating_duration_since(*at) < LIFETIME);
        if waiting.len() >= CAPACITY {
            return Err("opencode_ticket_capacity");
        }
        waiting.insert(id.clone(), (now, ticket));
        Ok(id)
    }

    /// Consumes ticket `id`, if it is still waiting. Taken once, whatever
    /// the caller then finds wrong with it.
    pub(crate) fn take(&self, id: &str, now: Instant) -> Option<Ticket> {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, ticket) = waiting.remove(id)?;
        (now.saturating_duration_since(at) < LIFETIME).then_some(ticket)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::store::SessionKind;

    fn ticket() -> Ticket {
        Ticket {
            holder: ProcessInfo {
                pid: 10,
                parent: 1,
                uid: 501,
                start: 7,
            },
            target: Target::new(SessionKind::OpenCode, "ses_Synthetic1"),
            tool: "ask_owner_question".into(),
            args: digest("{}"),
            generation: 3,
        }
    }

    #[test]
    fn a_ticket_is_random_well_formed_and_taken_once() {
        let tickets = Tickets::default();
        let now = Instant::now();
        let first = tickets.issue(ticket(), now).unwrap();
        let second = tickets.issue(ticket(), now).unwrap();
        assert_ne!(first, second);
        assert!(well_formed(&first), "{first}");
        assert_eq!(tickets.take(&first, now), Some(ticket()));
        assert_eq!(tickets.take(&first, now), None);
        assert!(!well_formed("oct_short"));
        assert!(!well_formed(&first.replace(PREFIX, "tk_")));
    }

    #[test]
    fn an_expired_ticket_is_gone_and_capacity_is_bounded() {
        let tickets = Tickets::default();
        let now = Instant::now();
        let old = tickets.issue(ticket(), now).unwrap();
        assert_eq!(tickets.take(&old, now + LIFETIME), None);
        for _ in 0..CAPACITY {
            tickets.issue(ticket(), now).unwrap();
        }
        assert_eq!(
            tickets.issue(ticket(), now),
            Err("opencode_ticket_capacity")
        );
        // Expired tickets make room again.
        assert!(tickets.issue(ticket(), now + LIFETIME).is_ok());
        assert_eq!(tickets.len(), 1);
    }
}
