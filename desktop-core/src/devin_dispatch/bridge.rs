//! ACP lifecycle for one owned native child. This is deliberately independent
//! of socket authorization: only the authenticated driver may call relay().
//! No existing built-in conversation is adopted or discovered here.
use super::{
    requests::{Requests, Side},
    session::{Effect, Invalid, Session},
    turns::Foreground,
    wire,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
const MAX_SESSIONS: usize = 1;
const MAX_EARLY: usize = 128;
const MAX_EARLY_BYTES: usize = 2 * 1024 * 1024;
struct Live {
    actor: Session,
    params: Value,
    options: Value,
    commands: Value,
    closing: Option<Value>,
}
#[derive(Clone)]
struct Pending {
    original: Value,
    method: String,
    params: Value,
}
pub struct Bridge {
    ready: bool,
    initializing: bool,
    closed: bool,
    created: bool,
    requests: Requests,
    pending: BTreeMap<String, Pending>,
    sessions: BTreeMap<String, Live>,
    early: Vec<Value>,
    early_bytes: usize,
}
impl Default for Bridge {
    fn default() -> Self {
        Self {
            ready: false,
            initializing: false,
            closed: false,
            created: false,
            requests: Requests::new(Side::Frontend),
            pending: BTreeMap::new(),
            sessions: BTreeMap::new(),
            early: vec![],
            early_bytes: 0,
        }
    }
}
fn response(id: &Value, result: Value) -> Effect {
    Effect::Client(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn error(id: &Value, code: i32, message: &str) -> Effect {
    Effect::Client(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
}
fn array(value: &Value) -> Value {
    if value.is_null() {
        json!([])
    } else {
        value.clone()
    }
}
fn same_setup(a: &Value, b: &Value) -> bool {
    a["cwd"] == b["cwd"]
        && array(&a["additionalDirectories"]) == array(&b["additionalDirectories"])
        && array(&a["mcpServers"]) == array(&b["mcpServers"])
}
impl Bridge {
    fn forward(
        &mut self,
        frame: &Value,
        method: &str,
        params: Value,
    ) -> Result<Vec<Effect>, Invalid> {
        let wire = self
            .requests
            .start(frame["id"].clone(), method, params["sessionId"].as_str())
            .map_err(|_| Invalid::Frame)?;
        self.pending.insert(
            wire.clone(),
            Pending {
                original: frame["id"].clone(),
                method: method.into(),
                params: frame["params"].clone(),
            },
        );
        Ok(vec![Effect::Child(
            json!({"jsonrpc":"2.0","id":wire,"method":method,"params":params}),
        )])
    }
    pub fn frontend(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if self.closed {
            return Err(Invalid::Closed);
        }
        if frame["jsonrpc"] != "2.0" {
            return Err(Invalid::Frame);
        }
        let Some(method) = frame["method"].as_str() else {
            return self
                .sessions
                .values_mut()
                .next()
                .ok_or(Invalid::Unmatched)?
                .actor
                .answer(frame);
        };
        let id = &frame["id"];
        let params = &frame["params"];
        if method == "$/cancel_request" {
            let Ok(mapped) = self.requests.cancellation(&params["requestId"]) else {
                return Ok(vec![]);
            };
            return Ok(vec![Effect::Child(
                json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":mapped}}),
            )]);
        }
        if method == "session/cancel" {
            if let Some(s) = params["sessionId"]
                .as_str()
                .and_then(|sid| self.sessions.get_mut(sid))
            {
                return Ok(s.actor.cancel());
            }
            return Ok(vec![]);
        }
        if !Requests::valid_id(id) {
            return Err(Invalid::Frame);
        }
        if method == "initialize" {
            if self.ready || self.initializing {
                return Ok(vec![error(id, -32600, "Already initialized.")]);
            }
            let mapped = match wire::initialize_request(params) {
                Ok(v) => v,
                Err(_) => {
                    return Ok(vec![error(
                        id,
                        -32022,
                        "This Relay adapter requires ACP v2.",
                    )])
                }
            };
            let out = self.forward(frame, method, mapped)?;
            self.initializing = true;
            return Ok(out);
        }
        if !self.ready {
            return Ok(vec![error(id, -32000, "Initialize first.")]);
        }
        if method == "session/new" {
            if self.created
                || self.sessions.len() >= MAX_SESSIONS
                || self.pending.values().any(|p| p.method == "session/new")
            {
                return Ok(vec![error(id, -32000, "Open-session limit reached.")]);
            }
            if !params["cwd"]
                .as_str()
                .is_some_and(|cwd| std::path::Path::new(cwd).is_absolute())
            {
                return Ok(vec![error(
                    id,
                    -32602,
                    "An absolute working directory is required.",
                )]);
            }
            return self.forward(frame, method, params.clone());
        }
        if method == "session/list" {
            if !params["cursor"].is_null() {
                return Ok(vec![error(
                    id,
                    -32602,
                    "No continuation cursor was issued.",
                )]);
            }
            let rows:Vec<_>=self.sessions.iter().filter(|(_,s)|s.closing.is_none() && (params["cwd"].is_null()||s.params["cwd"]==params["cwd"])).map(|(sid,s)|json!({"sessionId":sid,"cwd":s.params["cwd"],"additionalDirectories":array(&s.params["additionalDirectories"])})).collect();
            return Ok(vec![response(id, json!({"sessions":rows}))]);
        }
        let Some(sid) = params["sessionId"].as_str() else {
            return Ok(vec![error(id, -32602, "A session ID is required.")]);
        };
        if matches!(
            method,
            "session/prompt" | "session/set_config_option" | "session/resume"
        ) && self
            .pending
            .values()
            .any(|p| p.params["sessionId"].as_str() == Some(sid))
        {
            return Ok(vec![error(
                id,
                -32602,
                "Wait for this session's configuration request to finish.",
            )]);
        }
        let Some(live) = self.sessions.get_mut(sid) else {
            return Ok(vec![if method == "session/close" {
                response(id, json!({}))
            } else {
                error(id, -32002, "This invocation does not own that session.")
            }]);
        };
        if live.closing.is_some() {
            return Ok(vec![error(id, -32002, "Session is closing.")]);
        }
        match method {
            "session/prompt" => live.actor.prompt(frame),
            "session/resume" => {
                if !same_setup(&live.params, params) {
                    return Ok(vec![error(
                        id,
                        -32602,
                        "Resume requires the same directory and MCP configuration.",
                    )]);
                }
                let mut out = vec![];
                if !params["replayFrom"].is_null() {
                    if params["replayFrom"] != json!({"type":"start"}) {
                        return Ok(vec![error(id, -32602, "Unsupported replay cursor.")]);
                    }
                    out = match live.actor.replay() {
                        Ok(out) => out,
                        Err(_) => {
                            return Ok(vec![error(
                                id,
                                -32002,
                                "Conversation replay is no longer retained.",
                            )])
                        }
                    };
                    out.push(Effect::Client(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"replay_complete"}}})));
                }
                let state = match live.actor.foreground() {
                    Foreground::Idle => "idle",
                    Foreground::RequiresAction => "requires_action",
                    _ => "running",
                };
                out.push(Effect::Client(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"state_update","state":state}}})));
                out.push(response(
                    id,
                    json!({"configOptions":live.options,"availableCommands":live.commands}),
                ));
                Ok(out)
            }
            "session/close" => {
                live.closing = Some(id.clone());
                if live.actor.foreground() == Foreground::Idle {
                    return Ok(vec![Effect::TerminateChild]);
                }
                Ok(live.actor.cancel())
            }
            "session/set_config_option" => {
                if live.actor.foreground() != Foreground::Idle {
                    return Ok(vec![error(
                        id,
                        -32602,
                        "Wait for the current turn before changing configuration.",
                    )]);
                }
                if params["type"] != "id" || !params["value"].is_string() {
                    return Ok(vec![error(id, -32602, "Unsupported configuration value.")]);
                }
                let option = live
                    .options
                    .as_array()
                    .and_then(|os| os.iter().find(|o| o["configId"] == params["configId"]));
                if !option.is_some_and(|o| {
                    o["options"]
                        .as_array()
                        .is_some_and(|os| os.iter().any(|v| v["value"] == params["value"]))
                }) {
                    return Ok(vec![error(id, -32602, "Unknown configuration choice.")]);
                }
                if params["configId"] == "mode" {
                    self.forward(
                        frame,
                        "session/set_mode",
                        json!({"sessionId":sid,"modeId":params["value"]}),
                    )
                } else {
                    let mut mapped = params.clone();
                    mapped.as_object_mut().unwrap().remove("type");
                    self.forward(frame, method, mapped)
                }
            }
            _ => Ok(vec![error(id, -32601, "Unsupported method.")]),
        }
    }
    /// Called only for a Core-authorized ticket after final policy checks and
    /// durable Submitted. It never accepts work for an unknown/closing chat.
    pub fn can_relay(&self, sid: &str) -> bool {
        !self.closed
            && self
                .sessions
                .get(sid)
                .is_some_and(|s| s.closing.is_none() && s.actor.foreground() == Foreground::Idle)
            && self
                .pending
                .values()
                .all(|p| p.params["sessionId"].as_str() != Some(sid))
    }
    pub fn relay_state(&self) -> Option<(String, bool)> {
        self.sessions
            .keys()
            .next()
            .map(|sid| (sid.clone(), self.can_relay(sid)))
    }
    pub fn relay(
        &mut self,
        sid: &str,
        ticket: &str,
        message: &str,
        text: &str,
    ) -> Result<Vec<Effect>, Invalid> {
        let live = self
            .sessions
            .get_mut(sid)
            .filter(|s| s.closing.is_none())
            .ok_or(Invalid::Session)?;
        live.actor.relay(ticket, message, text)
    }
    pub fn child(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if self.closed {
            return Err(Invalid::Closed);
        }
        if frame["jsonrpc"] != "2.0" {
            return Err(Invalid::Frame);
        }
        if frame.get("method").is_none() {
            if let Some(wire) = frame["id"]
                .as_str()
                .filter(|id| self.pending.contains_key(*id))
            {
                if frame.get("result").is_some() == frame.get("error").is_some() {
                    return Err(Invalid::Frame);
                }
                let pending = self.pending.remove(wire).unwrap();
                let _ = self
                    .requests
                    .response(&frame["id"])
                    .map_err(|_| Invalid::Unmatched)?;
                if let Some(err) = frame.get("error") {
                    if pending.method == "initialize" {
                        self.initializing = false;
                    }
                    return Ok(vec![Effect::Client(
                        json!({"jsonrpc":"2.0","id":pending.original,"error":err}),
                    )]);
                }
                let result = &frame["result"];
                match pending.method.as_str() {
                    "initialize" => {
                        let mapped =
                            wire::initialize_response(result).map_err(|_| Invalid::Frame)?;
                        self.ready = true;
                        self.initializing = false;
                        let mut out = vec![response(&pending.original, mapped)];
                        let early = std::mem::take(&mut self.early);
                        self.early_bytes = 0;
                        for event in early {
                            out.extend(self.child(&event)?);
                        }
                        Ok(out)
                    }
                    "session/new" => {
                        let sid = result["sessionId"]
                            .as_str()
                            .filter(|sid| valid_session(sid))
                            .ok_or(Invalid::Session)?;
                        if self.sessions.contains_key(sid) {
                            return Err(Invalid::Session);
                        }
                        let mut options = if result["configOptions"].is_null() {
                            json!([])
                        } else {
                            wire::config_options(&result["configOptions"])
                                .map_err(|_| Invalid::Frame)?
                        };
                        if let Some(modes) = result["modes"].as_object() {
                            if !options
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|o| o["configId"] == "mode")
                            {
                                let available = modes
                                    .get("availableModes")
                                    .and_then(Value::as_array)
                                    .ok_or(Invalid::Frame)?;
                                let choices: Vec<_> = available
                                    .iter()
                                    .map(|m| json!({"value":m["id"],"name":m["name"]}))
                                    .collect();
                                options.as_array_mut().unwrap().push(json!({"configId":"mode","name":"Mode","type":"select","currentValue":modes.get("currentModeId"),"options":choices}));
                            }
                        }
                        let commands = if result["availableCommands"].is_null() {
                            json!([])
                        } else {
                            wire::commands(&result["availableCommands"])
                                .map_err(|_| Invalid::Frame)?
                        };
                        let mapped = json!({"sessionId":sid,"configOptions":options,"availableCommands":commands});
                        self.created = true;
                        self.sessions.insert(
                            sid.into(),
                            Live {
                                actor: Session::new(sid)?,
                                params: pending.params,
                                options,
                                commands,
                                closing: None,
                            },
                        );
                        let mut out = vec![response(&pending.original, mapped)];
                        let early = std::mem::take(&mut self.early);
                        self.early_bytes = 0;
                        for event in early {
                            out.extend(self.child(&event)?);
                        }
                        Ok(out)
                    }
                    "session/set_mode" | "session/set_config_option" => {
                        let live = pending.params["sessionId"]
                            .as_str()
                            .and_then(|sid| self.sessions.get_mut(sid))
                            .ok_or(Invalid::Session)?;
                        if result["configOptions"].is_array() {
                            live.options = wire::config_options(&result["configOptions"])
                                .map_err(|_| Invalid::Frame)?;
                        } else if pending.method == "session/set_mode" {
                            for o in live.options.as_array_mut().unwrap() {
                                if o["configId"] == "mode" {
                                    o["currentValue"] = pending.params["value"].clone();
                                }
                            }
                        }
                        Ok(vec![response(
                            &pending.original,
                            json!({"configOptions":live.options}),
                        )])
                    }
                    _ => Err(Invalid::Unmatched),
                }
            } else {
                // One native chat per child invocation. Uncorrelated replies
                // cannot settle its turn or close the child.
                for live in self.sessions.values_mut() {
                    if let Ok(mut out) = live.actor.completed(frame) {
                        if live.closing.is_some() {
                            out.push(Effect::TerminateChild);
                        }
                        return Ok(out);
                    }
                }
                Err(Invalid::Unmatched)
            }
        } else {
            let method = frame["method"].as_str().ok_or(Invalid::Frame)?;
            if method.starts_with('_') && frame.get("id").is_none() {
                if !self.ready {
                    let bytes = frame.to_string().len();
                    if self.early.len() >= MAX_EARLY
                        || self.early_bytes.saturating_add(bytes) > MAX_EARLY_BYTES
                    {
                        return Err(Invalid::Frame);
                    }
                    self.early.push(frame.clone());
                    self.early_bytes += bytes;
                    return Ok(vec![]);
                }
                if frame["params"]["sessionId"].is_null()
                    || frame["params"]["sessionId"]
                        .as_str()
                        .is_some_and(|sid| self.sessions.contains_key(sid))
                {
                    return Ok(vec![Effect::Client(frame.clone())]);
                }
                return Ok(vec![]);
            }
            if frame["params"]["sessionId"].is_null() {
                // Unknown notifications are ignored; unnegotiated global
                // client requests are explicitly refused, never answered.
                return Ok(if frame.get("id").is_some() {
                    vec![Effect::Child(
                        json!({"jsonrpc":"2.0","id":frame["id"],"error":{"code":-32601,"message":"Client method not negotiated."}}),
                    )]
                } else {
                    vec![]
                });
            }
            let sid = frame["params"]["sessionId"]
                .as_str()
                .ok_or(Invalid::Session)?;
            let Some(live) = self.sessions.get_mut(sid) else {
                if self.pending.values().any(|p| p.method == "session/new") {
                    let bytes = frame.to_string().len();
                    if self.early.len() >= MAX_EARLY
                        || self.early_bytes.saturating_add(bytes) > MAX_EARLY_BYTES
                    {
                        return Err(Invalid::Frame);
                    }
                    self.early.push(frame.clone());
                    self.early_bytes += bytes;
                }
                return Ok(if frame.get("id").is_some() {
                    vec![Effect::Child(
                        json!({"jsonrpc":"2.0","id":frame["id"],"error":{"code":-32002,"message":"Unknown owned session."}}),
                    )]
                } else {
                    vec![]
                });
            };
            if frame["method"] == "session/update" {
                let kind = frame["params"]["update"]["sessionUpdate"]
                    .as_str()
                    .ok_or(Invalid::Frame)?;
                let mut frame = frame.clone();
                if kind == "current_mode_update" {
                    for o in live.options.as_array_mut().unwrap() {
                        if o["configId"] == "mode" {
                            o["currentValue"] = frame["params"]["update"]["currentModeId"].clone();
                        }
                    }
                    frame["params"]["update"] = json!({"sessionUpdate":"config_option_update","configOptions":live.options});
                }
                let out = live.actor.child_update(&frame)?;
                for e in &out {
                    if let Effect::Client(f) = e {
                        let u = &f["params"]["update"];
                        if u["sessionUpdate"] == "config_option_update" {
                            live.options = u["configOptions"].clone();
                        }
                        if u["sessionUpdate"] == "available_commands_update" {
                            live.commands = u["availableCommands"].clone();
                        }
                    }
                }
                Ok(out)
            } else {
                live.actor.child_request(frame)
            }
        }
    }
    pub fn disconnected(&mut self) -> Vec<Effect> {
        self.closed = true;
        let mut out = vec![];
        for (_, mut live) in std::mem::take(&mut self.sessions) {
            out.extend(live.actor.disconnected());
            if let Some(id) = live.closing.take() {
                out.push(response(&id, json!({})));
            }
        }
        for (_, p) in std::mem::take(&mut self.pending) {
            out.push(error(
                &p.original,
                -32000,
                "The owned Devin connection closed.",
            ));
        }
        self.early.clear();
        self.early_bytes = 0;
        out
    }
}
fn valid_session(sid: &str) -> bool {
    let b = sid.as_bytes();
    (2..=128).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}
#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
