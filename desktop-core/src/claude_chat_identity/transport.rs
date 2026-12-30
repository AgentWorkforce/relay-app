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
    registry::{Call, Connection, Registry, Scope},
};
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Instant,
};

/// The core route the helper posts each frame to.
pub(crate) const ROUTE: &str = "/claude-chat/mcp";
/// The single tool this transport exposes.
pub(crate) const TOOL: &str = "send_relay_message";
/// The MCP versions this transport speaks, newest first.
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_BODY: usize = 1 << 20;
const MAX_TEXT: usize = 32 << 10;
const MAX_ID: usize = 256;
/// Each connection remembers at most this many request-id → receipt links
/// for cancellation; the registry itself caps pending calls per connection.
const MAX_LINKS: usize = 64;
/// Bounded number of live helper connections.
const MAX_CONNECTIONS: usize = 32;

const PENDING_REFUSED: &str =
    "Agent Relay could not queue this native call. No action has run. Do not repeat an ambiguous send.";

/// What Core supplies. Every value comes from Core's own authenticated
/// selection and installer, never from the MCP request.
pub(crate) trait Host: Send + Sync {
    /// The current authenticated Relay + Claude provider selection. `None`
    /// refuses the call before any receipt exists.
    fn scope(&self) -> Option<Scope>;
    /// The server key the installed Claude Desktop config names the helper
    /// by. The native tool name in provider evidence is `<server>__<tool>`.
    fn server(&self) -> String;
    /// A call was queued. The verifier may begin bounded authenticated reads
    /// for this receipt. It must not execute anything before a witness, and
    /// must take the call from the registry (which consumes it) first.
    fn pending(&self, pending: Pending);
    /// The native caller cancelled the call or its connection closed. The
    /// registry entry is already retired; this is informational.
    fn retired(&self, digest: [u8; 32]);
}

/// Handed to the core verifier. Deliberately not Debug/Clone/Serialize: the
/// receipt itself is never included, only its digest.
pub(crate) struct Pending {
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

struct Conn {
    connection: Connection,
    initialized: bool,
    /// JSON-RPC request id → receipt digest.
    links: HashMap<String, [u8; 32]>,
}

pub(crate) struct Transport {
    registry: Arc<Registry>,
    host: Arc<dyn Host>,
    connections: Mutex<HashMap<Incarnation, Conn>>,
}

fn rpc_id(id: &Value) -> Option<String> {
    match id {
        Value::String(s) if !s.is_empty() && s.len() <= 128 => Some(format!("s:{s}")),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(format!("n:{n}")),
        _ => None,
    }
}

fn error(id: &Value, code: i32, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn bounded(value: &Value, max: usize) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() <= max && !s.contains('\0'))
}

/// Exactly `{to, text, reply_to?}` with bounded strings. Any other key,
/// including anything resembling an identity, sender, session, address
/// override or receipt, refuses the call. The returned object is the exact
/// argument object Claude sent, which provider evidence must match verbatim.
pub(crate) fn arguments(value: &Value) -> Option<Value> {
    let object: &Map<String, Value> = value.as_object()?;
    if object
        .keys()
        .any(|key| !matches!(key.as_str(), "to" | "text" | "reply_to"))
        || !bounded(object.get("to")?, MAX_ID)
        || !bounded(object.get("text")?, MAX_TEXT)
        || object.get("reply_to").is_some_and(|r| !bounded(r, MAX_ID))
    {
        return None;
    }
    Some(value.clone())
}

pub(crate) fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Send a text message on Agent Relay as this Claude Chat's own verified agent. The result is pending until Agent Relay verifies which Chat made the call; nothing is sent before that. Do not repeat a pending call.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "to": {"type": "string", "description": "Recipient agent name or address.", "maxLength": MAX_ID},
                "text": {"type": "string", "description": "Message text.", "maxLength": MAX_TEXT},
                "reply_to": {"type": "string", "description": "Optional message ID this replies to.", "maxLength": MAX_ID}
            },
            "required": ["to", "text"],
            "additionalProperties": false
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true}
    })
}

impl Transport {
    pub fn new(registry: Arc<Registry>, host: Arc<dyn Host>) -> Self {
        Self {
            registry,
            host,
            connections: Mutex::new(HashMap::new()),
        }
    }

    /// One posted helper envelope from a peer `peer.rs` verified for this
    /// request. `{"request": <frame>}` answers `Some(response)` (or `None`
    /// for a notification); `{"closed": true}` retires the connection.
    pub fn handle(
        &self,
        peer: Incarnation,
        body: &[u8],
        now: Instant,
    ) -> Result<Option<Value>, Refusal> {
        if body.len() > MAX_BODY {
            return Err(Refusal::InvalidEnvelope);
        }
        let envelope: Value = serde_json::from_slice(body).map_err(|_| Refusal::InvalidEnvelope)?;
        let object = envelope.as_object().ok_or(Refusal::InvalidEnvelope)?;
        // The helper's binding is checked by the route against Core's own
        // selection before this call; it is never an identity here.
        if object
            .keys()
            .any(|key| !matches!(key.as_str(), "binding" | "request" | "closed"))
        {
            return Err(Refusal::InvalidEnvelope);
        }
        match (object.get("request"), object.get("closed")) {
            (None, Some(Value::Bool(true))) => {
                self.close(peer);
                Ok(None)
            }
            (Some(request), None) if request.is_object() => Ok(self.frame(peer, request, now)?),
            _ => Err(Refusal::InvalidEnvelope),
        }
    }

    fn frame(
        &self,
        peer: Incarnation,
        request: &Value,
        now: Instant,
    ) -> Result<Option<Value>, Refusal> {
        let method = request["method"].as_str().unwrap_or_default();
        let notification = request.get("id").is_none();
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        if request["jsonrpc"] != "2.0" || method.is_empty() {
            return Ok((!notification).then(|| error(&id, -32600, "Invalid MCP request.")));
        }
        if notification {
            // Every other notification (initialized, progress, roots) is
            // accepted and ignored.
            if method == "notifications/cancelled" {
                self.cancel(peer, &request["params"]["requestId"]);
            }
            return Ok(None);
        }
        if rpc_id(&id).is_none() {
            return Ok(Some(error(
                &Value::Null,
                -32600,
                "Invalid MCP request identifier.",
            )));
        }
        Ok(Some(match method {
            "initialize" => self.initialize(peer, &id, &request["params"])?,
            "ping" => result(&id, json!({})),
            "tools/list" => match self.initialized(peer) {
                true => result(&id, json!({"tools":[tool()]})),
                false => error(&id, -32002, "MCP session is not initialized."),
            },
            "tools/call" => self.call(peer, &id, &request["params"], now),
            "resources/list" => result(&id, json!({"resources":[]})),
            "prompts/list" => result(&id, json!({"prompts":[]})),
            _ => error(&id, -32601, "Method not found."),
        }))
    }

    fn initialize(&self, peer: Incarnation, id: &Value, params: &Value) -> Result<Value, Refusal> {
        let requested = params["protocolVersion"].as_str().unwrap_or_default();
        let version = VERSIONS
            .iter()
            .find(|v| **v == requested)
            .unwrap_or(&VERSIONS[0]);
        let mut connections = self.connections.lock().map_err(|_| Refusal::Capacity)?;
        if !connections.contains_key(&peer) && connections.len() >= MAX_CONNECTIONS {
            return Err(Refusal::Capacity);
        }
        // A repeated initialize from the same incarnation keeps the same
        // connection; nothing in the request can choose another one.
        connections
            .entry(peer)
            .or_insert_with(|| Conn {
                connection: Connection::new(),
                initialized: false,
                links: HashMap::new(),
            })
            .initialized = true;
        Ok(result(
            id,
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "agent-relay-native-chat", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Agent Relay messaging for this Claude Chat. Every send returns pending first; nothing is sent until Agent Relay verifies which Chat made the call. Never repeat a pending call."
            }),
        ))
    }

    fn initialized(&self, peer: Incarnation) -> bool {
        self.connections.lock().is_ok_and(|c| {
            c.get(&peer)
                .is_some_and(|c| c.initialized && c.connection.is_open())
        })
    }

    fn call(&self, peer: Incarnation, id: &Value, params: &Value, now: Instant) -> Value {
        let Some(key) = rpc_id(id) else {
            return error(id, -32600, "Invalid MCP request identifier.");
        };
        if params["name"] != TOOL {
            return error(id, -32602, "Unknown tool.");
        }
        // `_meta` and any other parameter are ignored as authority; only the
        // exact arguments object is queued.
        let Some(arguments) = arguments(&params["arguments"]) else {
            return error(id, -32602, "Invalid send_relay_message arguments.");
        };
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
        let Some(conn) = connections
            .get_mut(&peer)
            .filter(|c| c.initialized && c.connection.is_open())
        else {
            return error(id, -32002, "MCP session is not initialized.");
        };
        if conn.links.contains_key(&key) {
            return error(id, -32000, PENDING_REFUSED);
        }
        let issued = match self.registry.issue(
            conn.connection.clone(),
            Call {
                native_tool: native_tool.clone(),
                arguments,
                scope: scope.clone(),
            },
            now,
        ) {
            Ok(issued) => issued,
            Err(_) => return error(id, -32000, PENDING_REFUSED),
        };
        if conn.links.len() >= MAX_LINKS {
            // Oldest links only serve cancellation; the registry keeps its
            // own TTL. Dropping a link never retires or extends a call.
            if let Some(oldest) = conn.links.keys().next().cloned() {
                conn.links.remove(&oldest);
            }
        }
        conn.links.insert(key, issued.digest);
        let connection = conn.connection.clone();
        drop(connections);
        self.host.pending(Pending {
            digest: issued.digest,
            connection,
            scope,
            native_tool,
            peer,
            issued_at: now,
        });
        result(id, issued.result())
    }

    /// `notifications/cancelled`: retire the call through the registry's
    /// shared cancellation handle, so a call a verifier already took
    /// (`Taken`) is retired too and can no longer pass `is_current`.
    /// A cancel for an unknown id is ignored.
    fn cancel(&self, peer: Incarnation, request_id: &Value) {
        let Some(key) = rpc_id(request_id) else {
            return;
        };
        let Some(digest) = self
            .connections
            .lock()
            .ok()
            .and_then(|mut c| c.get_mut(&peer)?.links.remove(&key))
        else {
            return;
        };
        self.registry.cancel(&digest);
        self.host.retired(digest);
    }

    /// Helper EOF or an incarnation that no longer exists: every queued call
    /// on that connection is retired and its `Connection` fence closes.
    pub fn close(&self, peer: Incarnation) {
        let removed = self
            .connections
            .lock()
            .ok()
            .and_then(|mut c| c.remove(&peer));
        if let Some(conn) = removed {
            self.registry.connection_closed(conn.connection);
            for digest in conn.links.into_values() {
                self.host.retired(digest);
            }
        }
    }

    /// Retire every connection whose helper incarnation is no longer live.
    pub fn retain_live(&self, live: impl Fn(&Incarnation) -> bool) {
        let gone: Vec<Incarnation> = self
            .connections
            .lock()
            .map(|c| c.keys().filter(|p| !live(p)).copied().collect())
            .unwrap_or_default();
        for peer in gone {
            self.close(peer);
        }
    }

    /// Sign-out, provider/account change or generation rotation.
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
