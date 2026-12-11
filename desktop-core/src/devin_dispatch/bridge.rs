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
mod child;
mod frontend;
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
    /// Called only for a Core-authorized ticket after final policy checks and
    /// durable Submitted. It never accepts work for an unknown/closing chat.
    pub fn can_relay(&self, sid: &str) -> bool {
        !self.closed
            && self
                .sessions
                .get(sid)
                .is_some_and(|s| s.closing.is_none() && s.actor.can_relay())
            && self
                .pending
                .values()
                .all(|p| p.params["sessionId"].as_str() != Some(sid))
    }
    pub fn accepted_prompts(&self) -> u64 {
        self.sessions
            .values()
            .map(|live| live.actor.accepted_prompts())
            .sum()
    }
    pub fn cancelling(&self) -> bool {
        self.sessions.values().any(|live| live.actor.cancelling())
    }
    pub fn relay_fits(&self, sid: &str, text: &str) -> bool {
        self.sessions
            .get(sid)
            .is_some_and(|live| live.actor.relay_fits(text))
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
