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
    pub helper_image: std::path::PathBuf,
    pub native_image: std::path::PathBuf,
    pub runtime_image: std::path::PathBuf,
    pub arguments: Vec<String>,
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
    Submitted {
        identity: String,
        receipt: R,
        begun: bool,
        written: bool,
    },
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
    accepting: Arc<AtomicBool>,
}
struct State<R> {
    attempts: BTreeMap<String, Attempt<R>>,
    closed: bool,
    highest: u64,
}
impl<R> State<R> {
    fn trim(&mut self) {
        while self.attempts.len() > MAX_ATTEMPTS {
            let old = self
                .attempts
                .iter()
                .find(|(_, a)| !matches!(a, Attempt::Submitted { .. }))
                .map(|(ticket, _)| ticket.clone());
            let Some(old) = old else {
                break;
            };
            self.attempts.remove(&old);
        }
    }
}
pub struct Registry<B, R> {
    helpers: Mutex<BTreeMap<(u32, i32, u64), Lease<B, R>>>,
    accepting: Arc<AtomicBool>,
    setting: tokio::sync::Mutex<()>,
}
impl<B, R> Default for Registry<B, R> {
    fn default() -> Self {
        Self {
            helpers: Mutex::new(BTreeMap::new()),
            accepting: Arc::new(AtomicBool::new(true)),
            setting: tokio::sync::Mutex::new(()),
        }
    }
}
pub struct Poll<B, R>(Lease<B, R>);
impl<B, R> Drop for Poll<B, R> {
    fn drop(&mut self) {
        self.0.inner.polling.store(false, Ordering::Release);
    }
}
fn sequence(ticket: &str) -> Option<u64> {
    if ticket.len() > 128
        || !ticket
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return None;
    }
    let (sequence, nonce) = ticket.split_once('_')?;
    if nonce.is_empty() {
        return None;
    }
    sequence.parse::<u64>().ok().filter(|s| *s > 0)
}
fn valid(ticket: &str) -> bool {
    sequence(ticket).is_some()
}

impl<B: Clone + Eq, R: Clone> Registry<B, R> {
    pub async fn setting(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.setting.lock().await
    }
    pub fn pause(&self) {
        self.accepting.store(false, Ordering::Release);
    }
    pub fn resume(&self) {
        self.accepting.store(true, Ordering::Release);
    }
    pub fn accepts(&self) -> bool {
        self.accepting.load(Ordering::Acquire)
    }
    /// A saved Off is confirmed only after all zero-write reservations have
    /// positively deferred, acknowledged a write, or reached a terminal state.
    /// A busy journal/ledger is pending, never evidence of confirmation.
    pub fn off_confirmed(&self) -> bool {
        let Ok(helpers) = self.helpers.try_lock() else {
            return false;
        };
        helpers.values().all(|lease| {
            lease.inner.state.try_lock().is_ok_and(|state| {
                !state
                    .attempts
                    .values()
                    .any(|a| matches!(a, Attempt::Submitted { written: false, .. }))
            })
        })
    }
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
                    highest: 0,
                }),
                polling: AtomicBool::new(false),
                accepting: self.accepting.clone(),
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
        if !self.inner.accepting.load(Ordering::Acquire) {
            return Err(Refused::Cancelled);
        }
        if let Some(old) = state.attempts.get(ticket) {
            return match old {
                Attempt::Submitted {
                    identity: original,
                    receipt,
                    ..
                } if original == identity => Ok(receipt.clone()),
                Attempt::Submitted { .. } => Err(Refused::ReceiptChanged),
                Attempt::Cancelled => Err(Refused::Cancelled),
                Attempt::Finished(_) => Err(Refused::ReceiptChanged),
            };
        }
        let ordinal = sequence(ticket).ok_or(Refused::Invalid)?;
        if ordinal <= state.highest {
            return Err(Refused::Cancelled);
        }
        if state
            .attempts
            .values()
            .any(|v| matches!(v, Attempt::Submitted { .. }))
        {
            return Err(Refused::Busy);
        }
        state.highest = ordinal;
        state.attempts.insert(ticket.into(), Attempt::Cancelled);
        state.trim();
        let receipt = prepare()?;
        state.attempts.insert(
            ticket.into(),
            Attempt::Submitted {
                identity: identity.into(),
                receipt: receipt.clone(),
                begun: false,
                written: false,
            },
        );
        state.trim();
        Ok(receipt)
    }
    /// Final authorization and durable Submitted run before returning a write
    /// permit. Off's gate is checked again inside the supplied journal callback.
    pub fn begin_write(
        &self,
        ticket: &str,
        prepare: impl FnOnce(&R) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let mut state = self.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        if state.closed || !self.inner.accepting.load(Ordering::Acquire) {
            return Err(Refused::Cancelled);
        }
        let Some(Attempt::Submitted {
            receipt,
            begun,
            written,
            ..
        }) = state.attempts.get_mut(ticket)
        else {
            return Err(Refused::Cancelled);
        };
        if *begun || *written {
            return Err(Refused::ReceiptChanged);
        }
        prepare(receipt)?;
        *begun = true;
        Ok(())
    }
    /// Called only after an actual provider write attempt has completed.
    pub fn written(&self, ticket: &str) -> Result<(), Refused> {
        let mut state = self.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        match state.attempts.get_mut(ticket) {
            Some(Attempt::Submitted {
                begun: true,
                written,
                ..
            }) => {
                *written = true;
                Ok(())
            }
            Some(Attempt::Finished(_)) => Ok(()),
            _ => Err(Refused::Cancelled),
        }
    }
    /// Positive zero-write acknowledgement, including a cancellation that
    /// arrives before a delayed Submit. Its tombstone fences that old ticket.
    pub fn defer(
        &self,
        ticket: &str,
        release: impl FnOnce(&R) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        if !valid(ticket) {
            return Err(Refused::Invalid);
        }
        let mut state = self.inner.state.lock().map_err(|_| Refused::Unavailable)?;
        match state.attempts.get(ticket) {
            Some(Attempt::Submitted {
                receipt,
                written: false,
                ..
            }) => release(receipt)?,
            Some(Attempt::Cancelled) => return Ok(()),
            Some(_) => return Err(Refused::ReceiptChanged),
            None => {}
        }
        state.highest = state.highest.max(sequence(ticket).ok_or(Refused::Invalid)?);
        state.attempts.insert(ticket.into(), Attempt::Cancelled);
        state.trim();
        Ok(())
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
                state.highest = state.highest.max(sequence(ticket).ok_or(Refused::Invalid)?);
                state.attempts.insert(ticket.into(), Attempt::Cancelled);
                state.trim();
                Ok(())
            }
            _ => Err(Refused::ReceiptChanged),
        }
    }
}
#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
