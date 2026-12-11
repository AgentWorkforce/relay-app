//! Per-helper admission ledger. Authorization is supplied by the private Core
//! route; this ledger only serializes it, fences cancellation races and binds
//! a provider receipt to the exact original full registration and processes.
use super::{proof::Verified, session::Delivery, setup::Scope};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
const MAX_HELPERS: usize = 16;
const MAX_ATTEMPTS: usize = 256;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding<B> {
    pub scope: Scope,
    pub generation: String,
    pub peer: Verified,
    pub registration: B,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    BindingChanged,
    Busy,
    Full,
    Invalid,
    Cancelled,
    ReceiptChanged,
    Unavailable,
}
#[derive(Clone)]
enum Attempt<R> {
    Cancelled,
    Submitted { identity: String, receipt: R },
    Finished(Delivery),
}
#[derive(Clone)]
pub struct Lease<B, R> {
    inner: Arc<Shared<B, R>>,
}
struct Shared<B, R> {
    binding: Binding<B>,
    state: Mutex<State<R>>,
    polling: AtomicBool,
}
struct State<R> {
    attempts: BTreeMap<String, Attempt<R>>,
    closed: bool,
}
pub struct Registry<B, R> {
    helpers: Mutex<BTreeMap<(u32, i32, u64), Lease<B, R>>>,
}
impl<B, R> Default for Registry<B, R> {
    fn default() -> Self {
        Self {
            helpers: Mutex::new(BTreeMap::new()),
        }
    }
}
pub struct Poll<B, R>(Lease<B, R>);
impl<B, R> Drop for Poll<B, R> {
    fn drop(&mut self) {
        self.0.inner.polling.store(false, Ordering::Release);
    }
}
fn valid(ticket: &str) -> bool {
    !ticket.is_empty()
        && ticket.len() <= 128
        && ticket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
impl<B: Clone + Eq, R: Clone> Registry<B, R> {
    pub fn lease(&self, binding: Binding<B>) -> Result<Lease<B, R>, Refused> {
        let mut helpers = self.helpers.lock().map_err(|_| Refused::Unavailable)?;
        let p = &binding.peer.helper;
        let key = (p.uid, p.pid, p.start);
        if let Some(old) = helpers.get(&key) {
            return if old.inner.binding == binding {
                Ok(old.clone())
            } else {
                Err(Refused::BindingChanged)
            };
        }
        if helpers.len() >= MAX_HELPERS {
            return Err(Refused::Full);
        }
        let lease = Lease {
            inner: Arc::new(Shared {
                binding,
                state: Mutex::new(State {
                    attempts: BTreeMap::new(),
                    closed: false,
                }),
                polling: AtomicBool::new(false),
            }),
        };
        helpers.insert(key, lease.clone());
        Ok(lease)
    }
    pub fn lookup(&self, uid: u32, pid: i32, start: u64) -> Result<Option<Lease<B, R>>, Refused> {
        Ok(self
            .helpers
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .get(&(uid, pid, start))
            .cloned())
    }
    pub fn bindings(&self) -> Result<Vec<Binding<B>>, Refused> {
        Ok(self
            .helpers
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .values()
            .map(|lease| lease.inner.binding.clone())
            .collect())
    }
    /// Retire only the peer's original birth. A reused PID is never its lease.
    /// The caller records these already-submitted receipts as in doubt.
    pub fn retire(&self, uid: u32, pid: i32, start: u64) -> Result<Vec<R>, Refused> {
        let removed = self
            .helpers
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .remove(&(uid, pid, start));
        let Some(lease) = removed else {
            return Ok(vec![]);
        };
        let mut state = lease.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        state.closed = true;
        Ok(std::mem::take(&mut state.attempts)
            .into_values()
            .filter_map(|a| match a {
                Attempt::Submitted { receipt, .. } => Some(receipt),
                _ => None,
            })
            .collect())
    }
}
impl<B: Clone + Eq, R: Clone> Lease<B, R> {
    pub fn binding(&self) -> &Binding<B> {
        &self.inner.binding
    }
    pub fn poll(&self) -> Result<Poll<B, R>, Refused> {
        if self
            .inner
            .state
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .closed
        {
            return Err(Refused::BindingChanged);
        }
        self.inner
            .polling
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Refused::Busy)?;
        Ok(Poll(self.clone()))
    }
    /// `prepare` rechecks current authority and performs claim+Submitted on
    /// Core's exact original bytes. It is never called for a cancelled attempt.
    /// Only this helper's lock is held during its journal I/O, not the map or
    /// the Core delivery mutex.
    pub fn submit(
        &self,
        ticket: &str,
        identity: &str,
        prepare: impl FnOnce() -> Result<R, Refused>,
    ) -> Result<R, Refused> {
        if !valid(ticket) || identity.is_empty() || identity.len() > 1024 {
            return Err(Refused::Invalid);
        }
        let mut state = self.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        if state.closed {
            return Err(Refused::BindingChanged);
        }
        if let Some(old) = state.attempts.get(ticket) {
            return match old {
                Attempt::Submitted {
                    identity: original,
                    receipt,
                } if original == identity => Ok(receipt.clone()),
                Attempt::Submitted { .. } => Err(Refused::ReceiptChanged),
                Attempt::Cancelled => Err(Refused::Cancelled),
                Attempt::Finished(_) => Err(Refused::ReceiptChanged),
            };
        }
        if state.attempts.len() >= MAX_ATTEMPTS {
            return Err(Refused::Full);
        }
        if state
            .attempts
            .values()
            .any(|v| matches!(v, Attempt::Submitted { .. }))
        {
            return Err(Refused::Busy);
        }
        let receipt = prepare()?;
        state.attempts.insert(
            ticket.into(),
            Attempt::Submitted {
                identity: identity.into(),
                receipt: receipt.clone(),
            },
        );
        Ok(receipt)
    }
    /// A cancel may arrive before Submit's socket request. Remember it even
    /// when no receipt exists yet; a later Submit cannot create a hidden claim.
    /// A caller uses a fresh attempt ticket for a still-unclaimed later retry.
    pub fn finish(
        &self,
        ticket: &str,
        outcome: Delivery,
        settle: impl FnOnce(&R, &Delivery) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        if !valid(ticket) {
            return Err(Refused::Invalid);
        }
        let mut state = self.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        if state.closed {
            return Err(Refused::BindingChanged);
        }
        match state.attempts.get(ticket) {
            Some(Attempt::Submitted { receipt, .. }) => {
                settle(receipt, &outcome)?;
                state
                    .attempts
                    .insert(ticket.into(), Attempt::Finished(outcome));
                Ok(())
            }
            Some(Attempt::Finished(old)) if *old == outcome => Ok(()),
            Some(Attempt::Cancelled) if outcome == Delivery::NotSubmitted => Ok(()),
            None if outcome == Delivery::NotSubmitted => {
                if state.attempts.len() >= MAX_ATTEMPTS {
                    return Err(Refused::Full);
                }
                state.attempts.insert(ticket.into(), Attempt::Cancelled);
                Ok(())
            }
            _ => Err(Refused::ReceiptChanged),
        }
    }
}
#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
