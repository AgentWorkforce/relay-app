//! Memory-only pending calls and their admission/completion cancellation fences.
//! A receipt locates work; it never names or authorizes a native sender.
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

mod queue;
pub(crate) use queue::QueueGate;

const TTL: Duration = Duration::from_secs(30);
const COMPLETION_TTL: Duration = Duration::from_secs(10 * 60);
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

/// Captured before asynchronous profile acquisition. Clones share cancellation,
/// account rotation and connection teardown; cloning never extends either TTL.
#[derive(Clone)]
pub(crate) struct Reservation {
    connection: Connection,
    deadline: Instant,
    completion_deadline: Instant,
    epoch: Arc<AtomicU64>,
    generation: u64,
    cancelled: Arc<AtomicBool>,
    consumed: Arc<AtomicBool>,
    issued: Arc<AtomicBool>,
    queue: Option<QueueGate>,
}

impl Reservation {
    fn live(&self, now: Instant) -> bool {
        self.connection.is_open()
            && self.epoch.load(Ordering::SeqCst) == self.generation
            && !self.is_cancelled()
            && self
                .queue
                .as_ref()
                .is_none_or(|queue| queue.is_current(now))
    }
    pub fn is_current(&self, now: Instant) -> bool {
        self.live(now) && now < self.deadline
    }
    pub fn completion_is_current(&self, now: Instant) -> bool {
        self.live(now) && now < self.completion_deadline
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(queue) = &self.queue {
            queue.cancel();
        }
    }
    pub fn same_handle(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    pub fn retention_deadline(&self) -> Instant {
        if self.consumed.load(Ordering::SeqCst) {
            self.completion_deadline
        } else {
            self.deadline
        }
    }
    pub fn retained(&self, now: Instant) -> bool {
        self.live(now) && now < self.retention_deadline()
    }
}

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

/// Consuming the call preserves the same fence for admission and completion.
pub(crate) struct Taken {
    pub call: Call,
    reservation: Reservation,
}

impl Taken {
    pub fn is_current(&self, scope: &Scope, now: Instant) -> bool {
        self.call.scope == *scope && self.reservation.is_current(now)
    }
    /// A known send result may be delivered after the admission deadline, but
    /// never after cancellation, teardown, scope/epoch change or completion TTL.
    pub fn completion_is_current(&self, scope: &Scope, now: Instant) -> bool {
        self.call.scope == *scope && self.reservation.completion_is_current(now)
    }
}

struct Entry {
    call: Option<Call>,
    bytes: usize,
    reservation: Reservation,
}
impl Entry {
    fn retained(&self, now: Instant) -> bool {
        if self.call.is_some() {
            self.reservation.is_current(now)
        } else {
            self.reservation.completion_is_current(now)
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Registry {
    entries: Arc<Mutex<HashMap<[u8; 32], Entry>>>,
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
pub(crate) struct Issued {
    pub receipt: String,
    pub digest: [u8; 32],
}

impl Issued {
    pub fn result(&self) -> Value {
        let correlation_id: String = self.digest.iter().map(|b| format!("{b:02x}")).collect();
        json!({
            "content":[{"type":"text","text":format!("Pending native thread verification. No action has run. Do not repeat this call while pending. Correlation ID: {correlation_id}. Use get_relay_call_status with that correlation_id to recover its result.")}],
            "structuredContent":{"agent_relay_native_call":{"v":1,"state":"pending","receipt":self.receipt,"correlation_id":correlation_id}},
            "isError":false
        })
    }
}

impl Registry {
    pub fn reserve(&self, connection: Connection, now: Instant) -> Reservation {
        self.reserve_with_queue(connection, now, None)
    }

    pub fn reserve_with_queue(
        &self,
        connection: Connection,
        now: Instant,
        queue: Option<QueueGate>,
    ) -> Reservation {
        Reservation {
            connection,
            deadline: now + TTL,
            completion_deadline: now + COMPLETION_TTL,
            epoch: self.epoch.clone(),
            generation: self.epoch.load(Ordering::SeqCst),
            cancelled: Arc::new(AtomicBool::new(false)),
            consumed: Arc::new(AtomicBool::new(false)),
            issued: Arc::new(AtomicBool::new(false)),
            queue,
        }
    }

    #[cfg(test)]
    pub fn issue(
        &self,
        connection: Connection,
        call: Call,
        now: Instant,
    ) -> Result<Issued, Refusal> {
        self.issue_reserved(&self.reserve(connection, now), call, now)
    }

    pub fn issue_reserved(
        &self,
        reservation: &Reservation,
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
        if !Arc::ptr_eq(&reservation.epoch, &self.epoch)
            || !reservation.is_current(now)
            || reservation.issued.load(Ordering::SeqCst)
        {
            return Err(Refusal::UnknownOrStale);
        }
        entries.retain(|_, entry| entry.retained(now));
        if entries.len() >= MAX_PENDING
            || entries
                .values()
                .filter(|entry| entry.reservation.connection == reservation.connection)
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
        reservation.issued.store(true, Ordering::SeqCst);
        entries.insert(
            digest,
            Entry {
                call: Some(call),
                bytes,
                reservation: reservation.clone(),
            },
        );
        Ok(Issued { receipt, digest })
    }

    /// Linearize queue commit against the request lifetime. The journal may
    /// finish registering after its caller timed out; that must not start work.
    pub fn commit_queue(&self, digest: &[u8; 32], now: Instant) -> bool {
        self.entries
            .lock()
            .ok()
            .and_then(|entries| {
                let entry = entries.get(digest)?;
                if !entry.reservation.is_current(now) {
                    return Some(false);
                }
                Some(
                    entry
                        .reservation
                        .queue
                        .as_ref()
                        .is_none_or(|queue| queue.commit(now)),
                )
            })
            .unwrap_or(false)
    }

    /// Take once before inspecting evidence. Even a failed verification consumes
    /// the call. Its cancellation entry remains until explicit completion/expiry.
    pub fn take_for_verification(
        &self,
        digest: &[u8; 32],
        connection: Connection,
        scope: &Scope,
        now: Instant,
    ) -> Result<Taken, Refusal> {
        let mut entries = self.entries.lock().map_err(|_| Refusal::Unavailable)?;
        let entry = entries.get_mut(digest).ok_or(Refusal::UnknownOrStale)?;
        let call = entry.call.take().ok_or(Refusal::UnknownOrStale)?;
        entry.bytes = 0;
        if entry.reservation.connection != connection
            || call.scope != *scope
            || !entry.reservation.is_current(now)
        {
            entry.reservation.cancel();
            return Err(Refusal::UnknownOrStale);
        }
        entry.reservation.consumed.store(true, Ordering::SeqCst);
        Ok(Taken {
            call,
            reservation: entry.reservation.clone(),
        })
    }

    pub fn cancel(&self, digest: &[u8; 32]) {
        if let Ok(mut entries) = self.entries.lock() {
            if let Some(entry) = entries.remove(digest) {
                entry.reservation.cancel();
            }
        }
    }

    /// The terminal result is retained elsewhere before releasing this handle.
    pub fn complete(&self, digest: &[u8; 32]) {
        self.cancel(digest);
    }

    pub fn connection_closed(&self, connection: Connection) {
        connection.0.store(true, Ordering::SeqCst);
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|_, entry| entry.reservation.connection != connection);
        }
    }

    pub fn invalidate(&self) {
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

    #[test]
    fn cancellation_before_admission_survives_the_profile_gap() {
        let registry = Registry::default();
        let now = Instant::now();
        let reservation = registry.reserve(Connection::new(), now);
        let guard = reservation.clone();
        guard.cancel();
        assert!(matches!(
            registry.issue_reserved(&reservation, call(), now),
            Err(Refusal::UnknownOrStale)
        ));
        assert!(registry.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn profile_work_never_refreshes_the_original_admission_deadline() {
        let registry = Registry::default();
        let now = Instant::now();
        let connection = Connection::new();
        let reservation = registry.reserve(connection.clone(), now);
        let issued = registry
            .issue_reserved(&reservation, call(), now + TTL - Duration::from_secs(1))
            .unwrap();
        assert!(matches!(
            registry.take_for_verification(&issued.digest, connection, &scope(), now + TTL),
            Err(Refusal::UnknownOrStale)
        ));
    }

    #[test]
    fn consumed_calls_keep_cancellation_after_admission_ttl_and_new_issues() {
        for retire in 0..4 {
            let registry = Registry::default();
            let now = Instant::now();
            let connection = Connection::new();
            let issued = registry.issue(connection.clone(), call(), now).unwrap();
            let taken = registry
                .take_for_verification(&issued.digest, connection.clone(), &scope(), now)
                .unwrap();
            let after = now + TTL + Duration::from_secs(1);
            assert!(!taken.is_current(&scope(), after));
            assert!(taken.completion_is_current(&scope(), after));
            registry.issue(connection.clone(), call(), after).unwrap();
            match retire {
                0 => registry.cancel(&issued.digest),
                1 => registry.complete(&issued.digest),
                2 => registry.connection_closed(connection),
                _ => registry.invalidate(),
            }
            assert!(!taken.completion_is_current(&scope(), after));
        }
    }

    #[test]
    fn completion_is_separately_bounded_and_scope_fenced() {
        let registry = Registry::default();
        let now = Instant::now();
        let connection = Connection::new();
        let issued = registry.issue(connection.clone(), call(), now).unwrap();
        let taken = registry
            .take_for_verification(&issued.digest, connection, &scope(), now)
            .unwrap();
        assert!(
            taken.completion_is_current(&scope(), now + COMPLETION_TTL - Duration::from_secs(1))
        );
        assert!(!taken.completion_is_current(&scope(), now + COMPLETION_TTL));
        let mut other = scope();
        other.provider_generation += 1;
        assert!(!taken.completion_is_current(&other, now + TTL));
    }

    #[test]
    fn reservations_are_bound_to_the_registry_epoch_and_owner() {
        let registry = Registry::default();
        let now = Instant::now();
        let reservation = registry.reserve(Connection::new(), now);
        assert!(matches!(
            Registry::default().issue_reserved(&reservation, call(), now),
            Err(Refusal::UnknownOrStale)
        ));
        registry.invalidate();
        assert!(matches!(
            registry.issue_reserved(&reservation, call(), now),
            Err(Refusal::UnknownOrStale)
        ));
    }

    #[test]
    fn a_cloned_consent_guard_cannot_mint_a_second_call() {
        let registry = Registry::default();
        let now = Instant::now();
        let connection = Connection::new();
        let reservation = registry.reserve(connection.clone(), now);
        let consent = reservation.clone();
        let issued = registry.issue_reserved(&reservation, call(), now).unwrap();
        assert!(matches!(
            registry.issue_reserved(&consent, call(), now),
            Err(Refusal::UnknownOrStale)
        ));
        assert!(registry
            .take_for_verification(&issued.digest, connection, &scope(), now)
            .unwrap()
            .is_current(&scope(), now));
    }
    #[test]
    fn queue_commit_preserves_the_original_witness_ttl() {
        let registry = Registry::default();
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(1));
        let connection = Connection::new();
        let reservation = registry.reserve_with_queue(connection.clone(), now, Some(queue));
        let issued = registry.issue_reserved(&reservation, call(), now).unwrap();
        assert!(registry.commit_queue(&issued.digest, now));
        let taken = registry
            .take_for_verification(&issued.digest, connection, &scope(), now)
            .unwrap();
        assert!(taken.is_current(&scope(), now + Duration::from_secs(2)));
        assert!(!taken.is_current(&scope(), now + TTL));
    }

    #[test]
    fn dropping_a_committed_request_cancels_the_same_taken_fence() {
        let registry = Registry::default();
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(1));
        let lifetime = queue.cancel_on_drop();
        let connection = Connection::new();
        let reservation = registry.reserve_with_queue(connection.clone(), now, Some(queue));
        let issued = registry.issue_reserved(&reservation, call(), now).unwrap();
        assert!(registry.commit_queue(&issued.digest, now));
        let taken = registry
            .take_for_verification(&issued.digest, connection, &scope(), now)
            .unwrap();
        drop(lifetime);
        assert!(!taken.is_current(&scope(), now));
        assert!(!taken.completion_is_current(&scope(), now));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_timed_out_detached_journal_phase_cannot_commit_late() {
        let registry = Registry::default();
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(2));
        let reservation = registry.reserve_with_queue(Connection::new(), now, Some(queue.clone()));
        let issued = registry.issue_reserved(&reservation, call(), now).unwrap();
        let (release, hold) = std::sync::mpsc::channel();
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let mut work = tokio::task::spawn_blocking(move || {
            let _ = started.send(());
            hold.recv_timeout(Duration::from_secs(3)).unwrap();
            registry.commit_queue(&issued.digest, Instant::now())
        });
        tokio::time::timeout(Duration::from_secs(2), started_rx)
            .await
            .unwrap()
            .unwrap();
        {
            let _lifetime = queue.cancel_on_drop();
            assert!(tokio::time::timeout(Duration::from_millis(20), &mut work)
                .await
                .is_err());
        }
        release.send(()).unwrap();
        assert!(!work.await.unwrap());
        assert!(!reservation.is_current(Instant::now()));
    }
}
