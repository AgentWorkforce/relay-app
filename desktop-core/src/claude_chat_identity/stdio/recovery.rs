//! Restore only a successfully negotiated protocol handshake after Core restarts.
//! The only retryable answer is Core's exact, pre-issue uninitialized refusal.
//! Timeouts, pending calls and every ambiguous answer are never replayed.
use super::*;
use std::collections::BTreeMap;
use std::time::Instant;

const CANCEL_TTL: Duration = Duration::from_secs(30);
const MAX_CANCELLATIONS: usize = 64;

#[derive(Clone)]
struct Handshake {
    body: Vec<u8>,
    version: String,
}

#[derive(Default)]
struct State {
    handshake: Option<Handshake>,
    closed: bool,
    cancelled: BTreeMap<String, Instant>,
    active: BTreeSet<String>,
}

struct Activity<'a> {
    recovery: &'a Recovery,
    key: Option<String>,
}
impl Drop for Activity<'_> {
    fn drop(&mut self) {
        if let (Some(key), Ok(mut state)) = (&self.key, self.recovery.state.lock()) {
            state.active.remove(key);
        }
    }
}

pub(super) struct Recovery {
    post: Post,
    state: Mutex<State>,
    recovering: Mutex<()>,
}

impl Recovery {
    pub(super) fn new(post: Post) -> Self {
        Self {
            post,
            state: Mutex::new(State::default()),
            recovering: Mutex::new(()),
        }
    }

    pub(super) fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            state.handshake = None;
        }
    }

    pub(super) fn cancel(&self, id: &Value) {
        let Some(key) = identifier(&json!({"id":id})) else {
            return;
        };
        if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            let active = state.active.clone();
            state
                .cancelled
                .retain(|key, expires| now < *expires || active.contains(key));
            if state.cancelled.len() >= MAX_CANCELLATIONS && !state.cancelled.contains_key(&key) {
                // Never forget an observed cancellation to make recovery work.
                state.closed = true;
                state.handshake = None;
            } else {
                state.cancelled.insert(key, now + CANCEL_TTL);
            }
        }
    }

    fn current(state: &State, request: &Value) -> bool {
        !state.closed
            && identifier(request).is_some_and(|key| {
                state.cancelled.get(&key).is_none_or(|expires| {
                    !state.active.contains(&key) && Instant::now() >= *expires
                })
            })
    }

    fn register(&self, request: &Value) -> Option<String> {
        let key = identifier(request);
        if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            let active = state.active.clone();
            state
                .cancelled
                .retain(|key, expires| now < *expires || active.contains(key));
            if let Some(key) = &key {
                state.active.insert(key.clone());
            }
        }
        key
    }

    pub(super) fn scheduled(&self, request: &Value) {
        let _ = self.register(request);
    }

    fn activity(&self, request: &Value) -> Activity<'_> {
        Activity {
            recovery: self,
            key: self.register(request),
        }
    }

    fn handshake(&self, request: &Value) -> Option<Handshake> {
        let state = self.state.lock().ok()?;
        Self::current(&state, request)
            .then(|| state.handshake.clone())
            .flatten()
    }

    fn may_post(&self, request: &Value) -> bool {
        // Admission is serialized with observed close/cancellation, never the
        // socket I/O. Control traffic must remain able to fence in-flight work.
        self.state
            .lock()
            .is_ok_and(|state| Self::current(&state, request))
    }

    fn remember(&self, request: &Value, body: &[u8], answer: &Result<(u16, Vec<u8>), ()>) {
        if request["method"] != "initialize" {
            return;
        }
        let Some(version) = negotiated(answer, &request["id"]) else {
            return;
        };
        if let Ok(mut state) = self.state.lock() {
            if Self::current(&state, request) {
                state.handshake = Some(Handshake {
                    body: body.to_vec(),
                    version,
                });
            }
        }
    }

    pub(super) fn forward(&self, binding: &Binding, request: &Value) -> Result<(u16, Vec<u8>), ()> {
        let _activity = self.activity(request);
        if !self.may_post(request) {
            return Err(());
        }
        let body = envelope(binding, request);
        let answer = (self.post)(&body);
        self.remember(request, &body, &answer);
        if request["method"] != "tools/call" || !uninitialized(&answer, &request["id"]) {
            return answer;
        }
        // At most one recovery is in flight. A contender keeps its definite
        // refusal; it never waits behind another request's socket timeout.
        let Ok(_recovering) = self.recovering.try_lock() else {
            return answer;
        };
        let Some(handshake) = self.handshake(request) else {
            return answer;
        };
        let Ok(original) = serde_json::from_slice::<Value>(&handshake.body) else {
            return answer;
        };
        if !self.may_post(request) {
            return answer;
        }
        let initialized = (self.post)(&handshake.body);
        if negotiated(&initialized, &original["request"]["id"]).as_deref()
            != Some(handshake.version.as_str())
            || !self.may_post(request)
        {
            return answer;
        }
        // Both exact -32002 sites precede registry issue and Host::pending.
        // Only that proven-no-queue frame is repeated, once, byte for byte.
        (self.post)(&body)
    }
}

fn response(answer: &Result<(u16, Vec<u8>), ()>, id: &Value) -> Option<Value> {
    let (200, bytes) = answer.as_ref().ok()? else {
        return None;
    };
    if bytes.len() > MAX_RESPONSE {
        return None;
    }
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let data = &value["data"];
    (value["ok"] == true && data.is_object() && data["jsonrpc"] == "2.0" && data["id"] == *id)
        .then(|| data.clone())
}

fn negotiated(answer: &Result<(u16, Vec<u8>), ()>, id: &Value) -> Option<String> {
    let data = response(answer, id)?;
    if data.get("error").is_some() {
        return None;
    }
    let version = data["result"]["protocolVersion"].as_str()?;
    (!version.is_empty() && version.len() <= 64).then(|| version.to_owned())
}

fn uninitialized(answer: &Result<(u16, Vec<u8>), ()>, id: &Value) -> bool {
    response(answer, id).is_some_and(|data| {
        data.as_object().is_some_and(|object| object.len() == 3)
            && data["error"]
                .as_object()
                .is_some_and(|object| object.len() == 2)
            && data["error"]["code"].as_i64() == Some(-32002)
            && data["error"]["message"] == "MCP session is not initialized."
    })
}

#[cfg(test)]
mod tests;
