//! Memory-only pending calls. A receipt locates a queued call; it never names
//! or authorizes a native sender. Verification consumes the entry first.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 256;
const MAX_PER_CONNECTION: usize = 8;
const MAX_CALL_BYTES: usize = 128 << 10;
const MAX_TOTAL_BYTES: usize = 4 << 20;

/// Server-owned transport slot. Never accepted from a request or put on wire.
#[derive(Clone)]
pub(crate) struct Connection(Arc<AtomicBool>);

impl Connection {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
    pub fn is_open(&self) -> bool {
        !self.0.load(Ordering::SeqCst)
    }
}
impl PartialEq for Connection {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Connection {}

/// Captured from the authenticated selected app/provider, not MCP arguments.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Scope {
    pub site: String,
    pub user: String,
    pub workspace: String,
    pub generation: u64,
    pub provider_account: String,
    pub provider_generation: u64,
}

pub(crate) struct Call {
    pub native_tool: String,
    pub arguments: Value,
    pub scope: Scope,
}

/// The consumed call retains its teardown/expiry fence during verification.
/// Its consumer must check this again immediately before an external effect.
pub(crate) struct Taken {
    pub call: Call,
    connection: Connection,
    deadline: Instant,
    epoch: Arc<AtomicU64>,
    generation: u64,
    cancelled: Arc<AtomicBool>,
}

impl Taken {
    pub fn is_current(&self, scope: &Scope, now: Instant) -> bool {
        self.connection.is_open()
            && now < self.deadline
            && self.call.scope == *scope
            && self.epoch.load(Ordering::SeqCst) == self.generation
            && !self.cancelled.load(Ordering::SeqCst)
    }
}

struct Entry {
    connection: Connection,
    call: Option<Call>,
    deadline: Instant,
    bytes: usize,
    generation: u64,
    cancelled: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Registry {
    entries: Mutex<HashMap<[u8; 32], Entry>>,
    epoch: Arc<AtomicU64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    InvalidCall,
    Capacity,
    Unavailable,
    UnknownOrStale,
}

/// Only this result exposes the fresh receipt, for one native MCP response.
/// Deliberately not Debug, Serialize, or Clone.
pub(crate) struct Issued {
    pub receipt: String,
    pub digest: [u8; 32],
}

impl Issued {
    pub fn result(&self) -> Value {
        json!({
            "content":[{"type":"text","text":"Pending native thread verification. No action has run. Do not repeat this call while pending."}],
            "structuredContent":{"agent_relay_native_call":{"v":1,"state":"pending","receipt":self.receipt}},
            "isError":false
        })
    }
}

impl Registry {
    pub fn issue(
        &self,
        connection: Connection,
        call: Call,
        now: Instant,
    ) -> Result<Issued, Refusal> {
        let bytes = serde_json::to_vec(&call.arguments)
            .map_err(|_| Refusal::InvalidCall)?
            .len();
        if !call.arguments.is_object()
            || bytes > MAX_CALL_BYTES
            || call.native_tool.is_empty()
            || call.native_tool.len() > 256
            || [
                &call.scope.site,
                &call.scope.user,
                &call.scope.workspace,
                &call.scope.provider_account,
            ]
            .iter()
            .any(|s| s.is_empty() || s.len() > 2048)
        {
            return Err(Refusal::InvalidCall);
        }
        let mut entries = self.entries.lock().map_err(|_| Refusal::Unavailable)?;
        if !connection.is_open() {
            return Err(Refusal::UnknownOrStale);
        }
        entries.retain(|_, entry| now < entry.deadline);
        if entries.len() >= MAX_PENDING
            || entries
                .values()
                .filter(|entry| entry.connection == connection)
                .count()
                >= MAX_PER_CONNECTION
            || entries.values().map(|entry| entry.bytes).sum::<usize>() + bytes > MAX_TOTAL_BYTES
        {
            return Err(Refusal::Capacity);
        }
        let mut random = [0u8; 32];
        getrandom::getrandom(&mut random).map_err(|_| Refusal::Unavailable)?;
        let receipt = format!("native-chat-call-v1.{}", URL_SAFE_NO_PAD.encode(random));
        let digest: [u8; 32] = Sha256::digest(receipt.as_bytes()).into();
        if entries.contains_key(&digest) {
            return Err(Refusal::Unavailable);
        }
        entries.insert(
            digest,
            Entry {
                connection,
                call: Some(call),
                deadline: now + TTL,
                bytes,
                generation: self.epoch.load(Ordering::SeqCst),
                cancelled: Arc::new(AtomicBool::new(false)),
            },
        );
        Ok(Issued { receipt, digest })
    }

    /// Take once, BEFORE inspecting native evidence. Success is only the
    /// original immutable call, not a verified actor. A failed scope or peer
    /// check consumes the attempt too and gives the same non-enumerating class.
    pub fn take_for_verification(
        &self,
        digest: &[u8; 32],
        connection: Connection,
        scope: &Scope,
        now: Instant,
    ) -> Result<Taken, Refusal> {
        let mut entries = self.entries.lock().map_err(|_| Refusal::Unavailable)?;
        let entry = entries.get_mut(digest).ok_or(Refusal::UnknownOrStale)?;
        // Retain only a bounded cancellation handle after consuming the call.
        // A second verifier cannot take it, and cancellation can still retire
        // an already-consumed call before its side effect.
        let call = entry.call.take().ok_or(Refusal::UnknownOrStale)?;
        entry.bytes = 0;
        if now >= entry.deadline
            || !connection.is_open()
            || entry.connection != connection
            || call.scope != *scope
            || entry.generation != self.epoch.load(Ordering::SeqCst)
            || entry.cancelled.load(Ordering::SeqCst)
        {
            entry.cancelled.store(true, Ordering::SeqCst);
            return Err(Refusal::UnknownOrStale);
        }
        Ok(Taken {
            call,
            connection: entry.connection.clone(),
            deadline: entry.deadline,
            epoch: self.epoch.clone(),
            generation: entry.generation,
            cancelled: entry.cancelled.clone(),
        })
    }

    /// A native cancellation also retires a call already being verified.
    pub fn cancel(&self, digest: &[u8; 32]) {
        if let Ok(mut entries) = self.entries.lock() {
            if let Some(entry) = entries.get_mut(digest) {
                entry.cancelled.store(true, Ordering::SeqCst);
                entry.call.take();
                entry.bytes = 0;
            }
        }
    }

    pub fn connection_closed(&self, connection: Connection) {
        if let Ok(mut entries) = self.entries.lock() {
            connection.0.store(true, Ordering::SeqCst);
            entries.retain(|_, entry| entry.connection != connection);
        } else {
            connection.0.store(true, Ordering::SeqCst);
        }
    }

    /// Sign-out, provider change and generation rotation retire all work.
    pub fn invalidate(&self) {
        // Also retire already-consumed calls whose verification is in flight.
        // Increment under the registry lock so a new issue cannot inherit the
        // old epoch while this invalidation is removing queued work.
        match self.entries.lock() {
            Ok(mut entries) => {
                self.epoch.fetch_add(1, Ordering::SeqCst);
                entries.clear();
            }
            Err(_) => {
                self.epoch.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope() -> Scope {
        Scope {
            site: "https://relay.example".into(),
            user: "owner".into(),
            workspace: "workspace".into(),
            generation: 4,
            provider_account: "claude-owner".into(),
            provider_generation: 9,
        }
    }
    fn call() -> Call {
        Call {
            native_tool: "agent-relay-aws__send_relay_message".into(),
            arguments: json!({"to":"peer","text":"synthetic"}),
            scope: scope(),
        }
    }

    #[test]
    fn result_is_pending_and_verification_consumes_before_any_identity_exists() {
        let connection = Connection::new();
        let registry = Registry::default();
        let now = Instant::now();
        let issued = registry.issue(connection.clone(), call(), now).unwrap();
        assert_eq!(
            issued.result()["structuredContent"]["agent_relay_native_call"]["state"],
            "pending"
        );
        assert!(issued.receipt.len() >= 43);
        let original = registry
            .take_for_verification(&issued.digest, connection.clone(), &scope(), now)
            .unwrap();
        assert_eq!(
            original.call.arguments,
            json!({"to":"peer","text":"synthetic"})
        );
        assert!(matches!(
            registry.take_for_verification(&issued.digest, connection.clone(), &scope(), now),
            Err(Refusal::UnknownOrStale)
        ));
    }

    #[test]
    fn wrong_connection_or_generation_consumes_and_cannot_be_replayed() {
        let connection = Connection::new();
        for wrong_connection in [false, true] {
            let registry = Registry::default();
            let now = Instant::now();
            let issued = registry.issue(connection.clone(), call(), now).unwrap();
            let mut changed = scope();
            let attempted_connection = if wrong_connection {
                Connection::new()
            } else {
                changed.generation += 1;
                connection.clone()
            };
            assert!(matches!(
                registry.take_for_verification(&issued.digest, attempted_connection, &changed, now),
                Err(Refusal::UnknownOrStale)
            ));
            assert!(matches!(
                registry.take_for_verification(&issued.digest, connection.clone(), &scope(), now),
                Err(Refusal::UnknownOrStale)
            ));
        }
    }

    #[test]
    fn every_account_scope_field_is_fenced() {
        let connection = Connection::new();
        for field in 0..5 {
            let registry = Registry::default();
            let now = Instant::now();
            let issued = registry.issue(connection.clone(), call(), now).unwrap();
            let mut changed = scope();
            match field {
                0 => changed.site.push_str("/other"),
                1 => changed.user.push('x'),
                2 => changed.workspace.push('x'),
                3 => changed.provider_account.push('x'),
                _ => changed.provider_generation += 1,
            }
            assert!(matches!(
                registry.take_for_verification(&issued.digest, connection.clone(), &changed, now),
                Err(Refusal::UnknownOrStale)
            ));
        }
    }

    #[test]
    fn ttl_close_and_rotation_retire_pending_work() {
        let now = Instant::now();
        for action in 0..3 {
            let connection = Connection::new();
            let registry = Registry::default();
            let issued = registry.issue(connection.clone(), call(), now).unwrap();
            match action {
                0 => registry.connection_closed(connection.clone()),
                1 => registry.invalidate(),
                _ => {}
            }
            let at = if action == 2 { now + TTL } else { now };
            assert!(matches!(
                registry.take_for_verification(&issued.digest, connection.clone(), &scope(), at),
                Err(Refusal::UnknownOrStale)
            ));
        }
    }

    #[test]
    fn concurrent_verifiers_cannot_take_the_same_call_twice() {
        let connection = Connection::new();
        let registry = std::sync::Arc::new(Registry::default());
        let now = Instant::now();
        let digest = registry
            .issue(connection.clone(), call(), now)
            .unwrap()
            .digest;
        let a = registry.clone();
        let b = registry.clone();
        let a_connection = connection.clone();
        let b_connection = connection.clone();
        let a = std::thread::spawn(move || {
            a.take_for_verification(&digest, a_connection, &scope(), now)
                .is_ok()
        });
        let b = std::thread::spawn(move || {
            b.take_for_verification(&digest, b_connection, &scope(), now)
                .is_ok()
        });
        assert_ne!(a.join().unwrap(), b.join().unwrap());
    }

    #[test]
    fn teardown_expiry_and_scope_change_still_apply_after_consumption() {
        for change in 0..5 {
            let registry = Registry::default();
            let connection = Connection::new();
            let now = Instant::now();
            let issued = registry.issue(connection.clone(), call(), now).unwrap();
            let taken = registry
                .take_for_verification(&issued.digest, connection.clone(), &scope(), now)
                .unwrap();
            assert!(taken.is_current(&scope(), now));
            let mut current = scope();
            match change {
                0 => registry.connection_closed(connection),
                1 => current.generation += 1,
                3 => registry.invalidate(),
                4 => registry.cancel(&issued.digest),
                _ => {}
            }
            assert!(!taken.is_current(&current, if change == 2 { now + TTL } else { now }));
        }
    }

    #[test]
    fn bounded_connections_cannot_exhaust_each_others_slots() {
        let connection = Connection::new();
        let registry = Registry::default();
        let now = Instant::now();
        for _ in 0..MAX_PER_CONNECTION {
            registry.issue(connection.clone(), call(), now).unwrap();
        }
        assert!(matches!(
            registry.issue(connection.clone(), call(), now),
            Err(Refusal::Capacity)
        ));
        assert!(registry.issue(Connection::new(), call(), now).is_ok());
        registry.connection_closed(connection.clone());
        assert!(!connection.is_open());
        assert!(matches!(
            registry.issue(connection.clone(), call(), now),
            Err(Refusal::UnknownOrStale)
        ));
        assert!(registry.issue(Connection::new(), call(), now).is_ok());
    }
}
