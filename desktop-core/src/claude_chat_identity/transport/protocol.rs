//! MCP envelopes, schemas and protocol dispatch. Call lifecycle and cancellation
//! remain in the parent transport; these handlers never infer a sender.
use super::{
    Admission, Conn, Incarnation, Refusal, Transport, MAX_CONNECTIONS, PENDING_REFUSED,
    STATUS_TOOL, TOOL,
};
use serde_json::{json, Map, Value};
use std::time::Instant;

/// The MCP versions this transport speaks, newest first.
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
pub(super) const MAX_BODY: usize = 1 << 20;
pub(super) const MAX_TEXT: usize = 32 << 10;
const MAX_ID: usize = 256;
pub(super) fn rpc_id(id: &Value) -> Option<String> {
    match id {
        Value::String(s) if !s.is_empty() && s.len() <= 128 => Some(format!("s:{s}")),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(format!("n:{n}")),
        _ => None,
    }
}

pub(super) fn error(id: &Value, code: i32, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

pub(super) fn result(id: &Value, result: Value) -> Value {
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

pub(crate) fn status_tool() -> Value {
    json!({
        "name": STATUS_TOOL,
        "description": "Read the retained result of one native Relay call by its correlation ID. This never sends or repeats a message.",
        "inputSchema": {"type":"object","properties":{"correlation_id":{"type":"string","minLength":64,"maxLength":64,"pattern":"^[0-9a-fA-F]{64}$"}},"required":["correlation_id"],"additionalProperties":false},
        "annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false}
    })
}

fn correlation(arguments: &Value) -> Option<[u8; 32]> {
    let object = arguments.as_object()?;
    if object.len() != 1 {
        return None;
    }
    let hex = object.get("correlation_id")?.as_str()?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(digest)
}

impl Transport {
    pub(super) fn handle_inner(
        &self,
        peer: Incarnation,
        body: &[u8],
        now: Instant,
        admission: Option<Admission>,
    ) -> Result<Option<Value>, Refusal> {
        if body.len() > MAX_BODY {
            return Err(Refusal::InvalidEnvelope);
        }
        let envelope: Value = serde_json::from_slice(body).map_err(|_| Refusal::InvalidEnvelope)?;
        let object = envelope.as_object().ok_or(Refusal::InvalidEnvelope)?;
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
            (Some(request), None) if request.is_object() => {
                self.frame(peer, request, now, admission)
            }
            _ => Err(Refusal::InvalidEnvelope),
        }
    }

    fn frame(
        &self,
        peer: Incarnation,
        request: &Value,
        now: Instant,
        admission: Option<Admission>,
    ) -> Result<Option<Value>, Refusal> {
        let method = request["method"].as_str().unwrap_or_default();
        let notification = request.get("id").is_none();
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        if request["jsonrpc"] != "2.0" || method.is_empty() {
            return Ok((!notification).then(|| error(&id, -32600, "Invalid MCP request.")));
        }
        if notification {
            if method == "notifications/cancelled" {
                self.cancel(peer, &request["params"]["requestId"], now);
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
            "tools/list" if self.initialized(peer) => {
                result(&id, json!({"tools":[tool(), status_tool()]}))
            }
            "tools/list" => error(&id, -32002, "MCP session is not initialized."),
            "tools/call" if request["params"]["name"] == STATUS_TOOL => {
                self.status(peer, &id, &request["params"])
            }
            "tools/call" => match admission {
                Some(admission) => {
                    self.call_reserved(peer, &id, &request["params"], now, admission)
                }
                None => match self.reserve_call(peer, request, now) {
                    Ok(admission) => {
                        self.call_reserved(peer, &id, &request["params"], now, admission)
                    }
                    Err(refusal) => refusal,
                },
            },
            "resources/list" => result(&id, json!({"resources":[]})),
            "prompts/list" => result(&id, json!({"prompts":[]})),
            _ => error(&id, -32601, "Method not found."),
        }))
    }

    pub(super) fn initialize(
        &self,
        peer: Incarnation,
        id: &Value,
        params: &Value,
    ) -> Result<Value, Refusal> {
        // A helper may only initialize and close, without making a tool call.
        // Reclaim dead incarnations before testing the bounded connection map;
        // still-live closed/cancelled peers retain their fences.
        self.retain_live_peers();
        let requested = params["protocolVersion"].as_str().unwrap_or_default();
        let version = VERSIONS
            .iter()
            .find(|v| **v == requested)
            .unwrap_or(&VERSIONS[0]);
        let mut connections = self.connections.lock().map_err(|_| Refusal::Capacity)?;
        if (!connections.contains_key(&peer) && connections.len() >= MAX_CONNECTIONS)
            || connections
                .get(&peer)
                .is_some_and(|c| !c.connection.is_open())
        {
            return Err(Refusal::Capacity);
        }
        connections
            .entry(peer)
            .or_insert_with(Conn::new)
            .initialized = true;
        Ok(result(
            id,
            json!({
                "protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"agent-relay-native-chat","version":env!("CARGO_PKG_VERSION")},
                "instructions":"Agent Relay messaging for this Claude Chat. Every send returns pending first; use its correlation ID with get_relay_call_status to recover the result. Never repeat a pending send."
            }),
        ))
    }

    fn initialized(&self, peer: Incarnation) -> bool {
        self.connections.lock().is_ok_and(|c| {
            c.get(&peer)
                .is_some_and(|c| c.initialized && c.connection.is_open())
        })
    }

    fn status(&self, peer: Incarnation, id: &Value, params: &Value) -> Value {
        if !self.initialized(peer) {
            return error(id, -32002, "MCP session is not initialized.");
        }
        let Some(digest) = correlation(&params["arguments"]) else {
            return error(id, -32602, "Invalid correlation_id.");
        };
        if self.host.scope().is_none() {
            return error(id, -32000, PENDING_REFUSED);
        }
        match self.host.call_status(peer, digest) {
            Some(status) => result(id, status),
            None => error(
                id,
                -32000,
                "Native call status is unavailable for this caller.",
            ),
        }
    }
}
