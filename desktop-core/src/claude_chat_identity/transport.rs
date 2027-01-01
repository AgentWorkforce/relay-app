//! Core side of the app-owned native Claude Chat MCP transport.
//!
//! Claude Desktop runs one local stdio helper (`stdio.rs`) shared by every
//! ordinary Chat thread; requests carry no thread identity. The helper only
//! forwards frames over the peer-authenticated session socket, so all MCP
//! handling happens here, after `peer.rs` verified the exact helper and its
//! official Claude Desktop parent chain.
//!
//! A `tools/call` never executes. It queues the exact immutable call in the
//! memory-only [`Registry`] and answers with the explicit pending result that
//! carries a fresh receipt. Only a later core verifier that finds that receipt
//! in the provider-authenticated native record (`evidence::inspect`) may act,
//! and only on the queued call, never on arguments copied from anywhere else.
//! No model-supplied identity, sender or address override is accepted.
use super::{
    peer::Incarnation,
    registry::{Call, Connection, QueueGate, Registry, Reservation, Scope},
};
use serde_json::Value;

mod protocol;
pub(crate) use protocol::arguments;
#[cfg(test)]
pub(crate) use protocol::tool;
use protocol::{error, result, rpc_id};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

/// The core route the helper posts each frame to.
pub(crate) const ROUTE: &str = "/claude-chat/mcp";
/// The single tool this transport exposes.
pub(crate) const TOOL: &str = "send_relay_message";
pub(crate) const STATUS_TOOL: &str = "get_relay_call_status";
/// Each connection remembers at most this many request-id → receipt links
/// for cancellation; the registry itself caps pending calls per connection.
const MAX_LINKS: usize = 64;
const MAX_ACTIVE: usize = 8;
/// Bounded number of live helper connections.
const MAX_CONNECTIONS: usize = 32;

const PENDING_REFUSED: &str =
    "Agent Relay could not queue this native call. No action has run. Do not repeat an ambiguous send.";

/// What Core supplies. Every value comes from Core's own authenticated
/// selection and installer, never from the MCP request.
pub(crate) trait Host: Send + Sync {
    /// Keep cancellation tombstones unless the helper incarnation is known
    /// to have ended. An unavailable process lookup is not proof of death.
    fn peer_may_be_live(&self, peer: &Incarnation) -> bool;
    /// The current authenticated Relay + Claude provider selection. `None`
    /// refuses the call before any receipt exists.
    fn scope(&self) -> Option<Scope>;
    /// The server key the installed Claude Desktop config names the helper
    /// by. The native tool name in provider evidence is `<server>__<tool>`.
    fn server(&self) -> String;
    /// A call was queued. The verifier may begin bounded authenticated reads
    /// for this receipt. It must not execute anything before a witness, and
    /// must take the call from the registry (which consumes it) first.
    fn pending(&self, pending: Pending) -> bool;
    /// Read-only recovery. The host checks its retained record's current stable
    /// account/provider scope; a digest is never send or sender authority.
    fn call_status(&self, _peer: Incarnation, _digest: [u8; 32]) -> Option<Value> {
        None
    }
    /// The native caller cancelled the call or its connection closed. The
    /// registry entry is already retired; this is informational.
    fn retired(&self, digest: [u8; 32]);
}

/// Handed to the core verifier. Deliberately not Debug/Clone/Serialize: the
/// receipt itself is never included, only its digest.
pub(crate) struct Pending {
    pub reservation_id: u64,
    pub digest: [u8; 32],
    pub connection: Connection,
    pub scope: Scope,
    pub native_tool: String,
    pub peer: Incarnation,
    pub issued_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The posted envelope was not a single bounded MCP frame.
    InvalidEnvelope,
    /// Too many live helper connections.
    Capacity,
}

/// A single-use ticket created before provider/profile work starts. Dropping
/// it on any early return cancels its fence without losing the request-id link.
pub(crate) struct Admission {
    reservation_id: u64,
    peer: Incarnation,
    key: String,
    arguments: Value,
    connection: Connection,
    reservation: Reservation,
    started_at: Instant,
    armed: bool,
}
impl Admission {
    pub fn guard(&self) -> Reservation {
        self.reservation.clone()
    }
    pub fn is_current(&self, now: Instant) -> bool {
        self.reservation.is_current(now)
    }
    pub fn reservation_id(&self) -> u64 {
        self.reservation_id
    }
}
impl Drop for Admission {
    fn drop(&mut self) {
        if self.armed {
            self.reservation.cancel();
        }
    }
}

struct Link {
    reservation: Reservation,
    digest: Option<[u8; 32]>,
    issued: bool,
}
impl Link {
    fn deadline(&self) -> Instant {
        self.reservation.retention_deadline()
    }
    fn live(&self, now: Instant) -> bool {
        self.reservation.retained(now)
    }
}
struct Conn {
    connection: Connection,
    initialized: bool,
    /// Includes pre-admission cancellation tombstones. Never evict live links.
    links: HashMap<String, Link>,
}
impl Conn {
    fn new() -> Self {
        Self {
            connection: Connection::new(),
            initialized: false,
            links: HashMap::new(),
        }
    }
}

pub(crate) struct Transport {
    registry: Registry,
    host: Arc<dyn Host>,
    connections: Mutex<HashMap<Incarnation, Conn>>,
    next_reservation: AtomicU64,
}

impl Transport {
    pub fn new(registry: &Registry, host: impl Host + 'static) -> Self {
        Self {
            registry: registry.clone(),
            host: Arc::new(host),
            connections: Mutex::new(HashMap::new()),
            next_reservation: AtomicU64::new(1),
        }
    }

    pub fn handle(
        &self,
        peer: Incarnation,
        body: &[u8],
        now: Instant,
    ) -> Result<Option<Value>, Refusal> {
        self.handle_inner(peer, body, now, None)
    }

    pub fn handle_reserved(
        &self,
        peer: Incarnation,
        body: &[u8],
        now: Instant,
        admission: Admission,
    ) -> Result<Option<Value>, Refusal> {
        self.handle_inner(peer, body, now, Some(admission))
    }

    /// Reserve before asynchronous profile acquisition. Failure is already a
    /// JSON-RPC response and must not start provider reads.
    pub fn reserve_call(
        &self,
        peer: Incarnation,
        request: &Value,
        now: Instant,
    ) -> Result<Admission, Value> {
        self.reserve_call_with_queue(peer, request, now, None)
    }

    pub fn reserve_call_with_queue(
        &self,
        peer: Incarnation,
        request: &Value,
        now: Instant,
        queue: Option<QueueGate>,
    ) -> Result<Admission, Value> {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let key = rpc_id(&id)
            .ok_or_else(|| error(&Value::Null, -32600, "Invalid MCP request identifier."))?;
        if request["jsonrpc"] != "2.0" || request["method"] != "tools/call" {
            return Err(error(&id, -32600, "Invalid MCP request."));
        }
        if request["params"]["name"] != TOOL {
            return Err(error(&id, -32602, "Unknown tool."));
        }
        let arguments = arguments(&request["params"]["arguments"])
            .ok_or_else(|| error(&id, -32602, "Invalid send_relay_message arguments."))?;
        let mut connections = self
            .connections
            .lock()
            .map_err(|_| error(&id, -32000, PENDING_REFUSED))?;
        let conn = connections
            .get_mut(&peer)
            .filter(|c| c.initialized && c.connection.is_open())
            .ok_or_else(|| error(&id, -32002, "MCP session is not initialized."))?;
        self.prune(conn, now);
        if conn.links.contains_key(&key)
            || conn.links.len() >= MAX_LINKS
            || conn.links.values().filter(|link| link.live(now)).count() >= MAX_ACTIVE
        {
            return Err(error(&id, -32000, PENDING_REFUSED));
        }
        let reservation_id = self
            .next_reservation
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |next| {
                next.checked_add(1)
            })
            .map_err(|_| error(&id, -32000, PENDING_REFUSED))?;
        let reservation = self
            .registry
            .reserve_with_queue(conn.connection.clone(), now, queue);
        conn.links.insert(
            key.clone(),
            Link {
                reservation: reservation.clone(),
                digest: None,
                issued: false,
            },
        );
        Ok(Admission {
            reservation_id,
            peer,
            key,
            arguments,
            connection: conn.connection.clone(),
            reservation,
            started_at: now,
            armed: true,
        })
    }

    fn call_reserved(
        &self,
        peer: Incarnation,
        id: &Value,
        params: &Value,
        now: Instant,
        mut admission: Admission,
    ) -> Value {
        if peer != admission.peer
            || rpc_id(id).as_ref() != Some(&admission.key)
            || params["name"] != TOOL
            || arguments(&params["arguments"]).as_ref() != Some(&admission.arguments)
            || !admission.is_current(now)
        {
            return error(id, -32000, PENDING_REFUSED);
        }
        let Some(scope) = self.host.scope() else {
            return error(id, -32000, PENDING_REFUSED);
        };
        let server = self.host.server();
        if server.is_empty() || server.len() > 128 || server.contains("__") {
            return error(id, -32000, PENDING_REFUSED);
        }
        let native_tool = format!("{server}__{TOOL}");
        let Ok(mut connections) = self.connections.lock() else {
            return error(id, -32000, PENDING_REFUSED);
        };
        let Some(conn) = connections.get_mut(&peer).filter(|c| {
            c.initialized && c.connection.is_open() && c.connection == admission.connection
        }) else {
            return error(id, -32002, "MCP session is not initialized.");
        };
        let Some(link) = conn
            .links
            .get_mut(&admission.key)
            .filter(|link| !link.issued && link.reservation.same_handle(&admission.reservation))
        else {
            return error(id, -32000, PENDING_REFUSED);
        };
        let issued = match self.registry.issue_reserved(
            &admission.reservation,
            Call {
                native_tool: native_tool.clone(),
                arguments: admission.arguments.clone(),
                scope: scope.clone(),
            },
            now,
        ) {
            Ok(issued) => issued,
            Err(_) => return error(id, -32000, PENDING_REFUSED),
        };
        link.digest = Some(issued.digest);
        link.issued = true;
        admission.armed = false;
        drop(connections);
        if !self.host.pending(Pending {
            reservation_id: admission.reservation_id,
            digest: issued.digest,
            connection: admission.connection.clone(),
            scope,
            native_tool,
            peer,
            issued_at: admission.started_at,
        }) {
            self.registry.cancel(&issued.digest);
            return error(id, -32000, PENDING_REFUSED);
        }
        result(id, issued.result())
    }

    fn prune(&self, conn: &mut Conn, now: Instant) {
        // Expired queued links and completed/cancelled issued links are safe
        // to remove. Consumed live links keep their full completion lifetime.
        conn.links.retain(|_, link| {
            let remove = now >= link.deadline() || (link.issued && !link.reservation.retained(now));
            if remove {
                if let Some(digest) = link.digest {
                    self.registry.cancel(&digest);
                }
            }
            !remove
        });
    }

    fn cancel(&self, peer: Incarnation, request_id: &Value, now: Instant) {
        let Some(key) = rpc_id(request_id) else {
            return;
        };
        let mut retired = Vec::new();
        if let Ok(mut connections) = self.connections.lock() {
            if !connections.contains_key(&peer) && connections.len() < MAX_CONNECTIONS {
                connections.insert(peer, Conn::new());
            }
            if let Some(conn) = connections
                .get_mut(&peer)
                .filter(|c| c.connection.is_open())
            {
                self.prune(conn, now);
                if let Some(link) = conn.links.get_mut(&key) {
                    link.reservation.cancel();
                    if let Some(digest) = link.digest.take() {
                        self.registry.cancel(&digest);
                        retired.push(digest);
                    }
                } else if conn.links.len() < MAX_LINKS {
                    let reservation = self.registry.reserve(conn.connection.clone(), now);
                    reservation.cancel();
                    conn.links.insert(
                        key,
                        Link {
                            reservation,
                            digest: None,
                            issued: false,
                        },
                    );
                } else {
                    // Never forget an overflow cancellation and later admit
                    // that id. Fence this incarnation until the helper exits.
                    self.registry.connection_closed(conn.connection.clone());
                    conn.initialized = false;
                    retired.extend(conn.links.drain().filter_map(|(_, link)| link.digest));
                }
            }
        }
        for digest in retired {
            self.host.retired(digest);
        }
    }

    pub fn close(&self, peer: Incarnation) {
        let retired = self
            .connections
            .lock()
            .ok()
            .and_then(|mut c| {
                if !c.contains_key(&peer) && c.len() < MAX_CONNECTIONS {
                    c.insert(peer, Conn::new());
                }
                let conn = c.get_mut(&peer)?;
                self.registry.connection_closed(conn.connection.clone());
                conn.initialized = false;
                Some(
                    conn.links
                        .drain()
                        .filter_map(|(_, link)| link.digest)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        for digest in retired {
            self.host.retired(digest);
        }
    }

    pub fn retain_live_peers(&self) {
        self.retain_live(|peer| self.host.peer_may_be_live(peer));
    }

    pub fn retain_live(&self, live: impl Fn(&Incarnation) -> bool) {
        let gone: Vec<Incarnation> = self
            .connections
            .lock()
            .map(|c| c.keys().filter(|p| !live(p)).copied().collect())
            .unwrap_or_default();
        for peer in gone {
            self.close(peer);
            if let Ok(mut connections) = self.connections.lock() {
                connections.remove(&peer);
            }
        }
    }

    pub fn invalidate(&self) {
        let all: Vec<Incarnation> = self
            .connections
            .lock()
            .map(|c| c.keys().copied().collect())
            .unwrap_or_default();
        for peer in all {
            self.close(peer);
        }
        self.registry.invalidate();
    }
}

#[cfg(test)]
mod tests;
