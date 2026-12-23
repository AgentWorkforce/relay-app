//! How the bridge asks the core: three routes of the session socket, each
//! naming the chat it acts for in [`SESSION_HEADER`]. The core verifies the
//! calling process and that chat (`docs/harnesses/aside.md` in
//! AgentWorkforce/relay); this side only carries the request and reports what
//! came back.
use agent_relay_node::relay::cli::{session_hook_socket, socket_response_with_headers};
use agent_relay_node::relay::outbound::ASIDE_SESSION_HEADER as SESSION_HEADER;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::time::Duration;

/// The core bounds its own work on a session request at a minute.
const TIMEOUT: Duration = Duration::from_secs(75);

/// What a tool asks the core for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Whoami,
    Agents,
    /// A direct message, or a reply beneath one with `reply_to`.
    Direct,
    /// A channel post, or a reply in a thread with `thread_id`.
    Channel,
}

impl Action {
    /// Its outcome matters: one that is unknown must not be tried again.
    pub fn sends(self) -> bool {
        matches!(self, Self::Direct | Self::Channel)
    }
}

/// One tool call with its arguments checked for shape, not for truth.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub action: Action,
    /// The chat's claimed Aside session ID: printable ASCII only.
    pub session_id: String,
    pub fields: Map<String, Value>,
}

/// Why a call has no answer. None of these is ever reported as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// No core took the request.
    Unreachable,
    /// The core said no.
    Refused { code: String, message: String },
    /// The request may have reached the core, which did not answer clearly.
    Unknown { sends: bool },
}

/// What the chat is told.
impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (code, message) = match self {
            Self::Unreachable => return f.write_str("Agent Relay cannot be reached on this computer, so nothing was sent. Ask the person to open Agent Relay, then try again."),
            Self::Unknown { sends: true } => return f.write_str("Agent Relay did not confirm this message. It may have been sent: do not send it again without checking first."),
            Self::Unknown { sends: false } => return f.write_str("Agent Relay did not answer. Try again shortly."),
            Self::Refused { code, message } => (code.as_str(), message.as_str()),
        };
        let advice = match code {
            "not_a_relay_session" => "This chat has not been added to Agent Relay, so it has no name there and nothing was sent. Ask the person to turn on Receive messages for this chat in Agent Relay. You cannot add it yourself.",
            "aside_session_not_verified" => "Agent Relay could not verify that this call comes from the chat in session_id, so nothing was sent. Check that session_id is this chat's own current Aside session ID. If it is, tell the person; do not try another ID.",
            "aside_not_supported" => return write!(f, "Agent Relay cannot send for an Aside chat on this computer, so nothing was sent: {message} Do not try again; tell the person. ({code})"),
            "rate_limited" => "Too many requests, so nothing was sent. Wait a minute, then try once more.",
            "reply_target_not_allowed" => "No message with that ID was delivered to this chat, so nothing was sent. Copy the ID from a message Agent Relay delivered here, or send without reply_to or thread_id.",
            _ => return write!(f, "Agent Relay refused this and sent nothing ({code}): {message}"),
        };
        write!(f, "{advice} ({code})")
    }
}

impl std::error::Error for CallError {}

pub trait Relay {
    fn call(&self, call: &Call) -> Result<Value, CallError>;
}

/// The core's session socket.
pub struct Socket {
    socket: Option<PathBuf>,
    development: bool,
}

/// The method, path and JSON body the core serves `call` at.
fn route(call: &Call) -> (&'static str, &'static str, Vec<u8>) {
    match call.action {
        Action::Whoami => ("GET", "/whoami", Vec::new()),
        Action::Agents => ("GET", "/agents", Vec::new()),
        Action::Direct => ("POST", "/send", recipient(&call.fields)),
        Action::Channel => ("POST", "/send", body(&call.fields)),
    }
}

/// The core takes a name in `to` and `agent@machine` in `address`. A
/// delivered message shows its sender as `@name`.
fn recipient(fields: &Map<String, Value>) -> Vec<u8> {
    let mut fields = fields.clone();
    if let Some(to) = fields.remove("to") {
        let to = to.as_str().unwrap_or_default();
        let to = to.strip_prefix('@').unwrap_or(to);
        let key = if to.contains('@') { "address" } else { "to" };
        fields.insert(key.into(), json!(to));
    }
    body(&fields)
}

fn body(fields: &Map<String, Value>) -> Vec<u8> {
    json!(fields).to_string().into_bytes()
}

impl Socket {
    pub fn new(socket: Option<PathBuf>, development: bool) -> Self {
        Self {
            socket,
            development,
        }
    }
}

impl Relay for Socket {
    fn call(&self, call: &Call) -> Result<Value, CallError> {
        let sends = call.action.sends();
        let build = crate::relay_build::hook_build(self.development);
        let socket =
            session_hook_socket(self.socket.as_deref(), &build).ok_or(CallError::Unreachable)?;
        let (method, path, body) = route(call);
        let claim = [(SESSION_HEADER, call.session_id.as_str())];
        let (status, answer) =
            socket_response_with_headers(&socket, method, path, &body, TIMEOUT, &claim)
                .map_err(|error| failed(&error.to_string(), sends))?;
        read(status, &answer, sends)
    }
}

/// The client's errors from before it writes anything; any other may follow
/// a request the core took.
fn failed(error: &str, sends: bool) -> CallError {
    let before = [
        "Agent Relay's session socket is unavailable",
        "Access to Agent Relay's session socket was refused",
        "The session socket is not served by your own Agent Relay core",
    ];
    if before.iter().any(|start| error.starts_with(start)) {
        CallError::Unreachable
    } else {
        CallError::Unknown { sends }
    }
}

/// The core's `{ok, data}` or `{ok, error}`; anything else is no answer.
fn read(status: u16, body: &[u8], sends: bool) -> Result<Value, CallError> {
    let unknown = CallError::Unknown { sends };
    let Ok(answer) = serde_json::from_slice::<Value>(body) else {
        return Err(unknown);
    };
    if status == 200 && answer["ok"] == true {
        return Ok(answer["data"].clone());
    }
    // A failure past the core, such as Relaycast timing out, can follow a
    // message that was sent.
    let definite = (400..500).contains(&status) || !sends;
    match (
        answer["error"]["code"].as_str(),
        answer["error"]["message"].as_str(),
    ) {
        (Some(code), Some(message)) if definite => Err(CallError::Refused {
            code: code.into(),
            message: message.into(),
        }),
        _ => Err(unknown),
    }
}

#[cfg(all(test, unix))]
mod tests;
