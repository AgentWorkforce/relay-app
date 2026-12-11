//! Foreground protocol actor for one new session on an owned v1 child.
//! Transport I/O and Core authorization are outside this actor. Relay admission
//! is callable only after Core's claim/submission checks; a busy actor reports
//! confirmed non-submission rather than hiding peer work behind a human turn.
use super::{
    requests::{Requests, Side},
    turns::{Admission, Foreground, Origin, Prompt, Turns},
    wire,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const MAX_HISTORY: usize = 2 * 1024 * 1024;
const MAX_TICKETS: usize = 256;
const MAX_TICKET_BYTES: usize = 8 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Inserted,
    InDoubt,
    NotSubmitted,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Child(Value),
    TerminateChild,
    Client(Value),
    Receipt { ticket: String, outcome: Delivery },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Frame,
    Session,
    Unmatched,
    Closed,
}
impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid Devin session state: {self:?}")
    }
}
impl std::error::Error for Invalid {}

struct Ticket {
    message_id: String,
    text: String,
    outcome: Option<Delivery>,
}

pub struct Session {
    sid: String,
    turns: Turns,
    requests: Requests,
    active_wire: Option<String>,
    ticket: Option<String>,
    serial: u64,
    history: Option<Vec<Value>>,
    history_bytes: usize,
    tickets: BTreeMap<String, Ticket>,
    ticket_bytes: usize,
    paused: bool,
    accepted_prompts: u64,
}
impl Session {
    /// The driver obtains `sid` only from a correlated session/new response.
    /// It must separately verify the owned child holds this exact native ID.
    pub fn new(sid: &str) -> Result<Self, Invalid> {
        if sid.is_empty() || sid.len() > 128 {
            return Err(Invalid::Session);
        }
        Ok(Self {
            sid: sid.into(),
            turns: Turns::default(),
            requests: Requests::new(Side::Child),
            active_wire: None,
            ticket: None,
            serial: 0,
            history: Some(vec![]),
            history_bytes: 0,
            tickets: BTreeMap::new(),
            ticket_bytes: 0,
            paused: false,
            accepted_prompts: 0,
        })
    }
    pub fn foreground(&self) -> Foreground {
        self.turns.foreground()
    }
    pub fn accepted_prompts(&self) -> u64 {
        self.accepted_prompts
    }
    pub fn cancelling(&self) -> bool {
        self.turns.foreground() == Foreground::Cancelling
    }
    pub fn relay_fits(&self, text: &str) -> bool {
        let params = json!({"sessionId":self.sid,"prompt":[{"type":"text","text":text}]});
        let frame = json!({"jsonrpc":"2.0","id":format!("relay:work:{}",u64::MAX),"method":"session/prompt","params":params});
        text.len() <= 512 * 1024 && frame.to_string().len() < 4 * 1024 * 1024
    }
    pub fn can_relay(&self) -> bool {
        !self.paused && self.turns.foreground() == Foreground::Idle
    }
    fn rpc_error(id: &Value, message: &str) -> Value {
        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":message}})
    }
    fn emit(&mut self, update: Value, retained: bool, out: &mut Vec<Effect>) {
        let frame = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":self.sid,"update":update}});
        if retained {
            let bytes = frame.to_string().len();
            if self.history_bytes.saturating_add(bytes) > MAX_HISTORY {
                self.history = None;
            } else if let Some(history) = self.history.as_mut() {
                history.push(frame.clone());
                self.history_bytes += bytes;
            }
        }
        out.push(Effect::Client(frame));
    }
    fn state(&mut self, state: &str, out: &mut Vec<Effect>) {
        self.emit(
            json!({"sessionUpdate":"state_update","state":state}),
            false,
            out,
        );
    }
    fn message_id(&self, serial: u64) -> String {
        format!("relay-message-{serial}")
    }
    fn echo(&mut self, prompt: &Prompt, out: &mut Vec<Effect>) -> Result<(), Invalid> {
        let params: Value = serde_json::from_str(&prompt.text).map_err(|_| Invalid::Frame)?;
        self.emit(json!({"sessionUpdate":"user_message","messageId":self.message_id(prompt.serial),"content":params["prompt"]}),true,out);
        Ok(())
    }
    fn start(&mut self, prompt: &Prompt, out: &mut Vec<Effect>) -> Result<(), Invalid> {
        let mut params: Value = serde_json::from_str(&prompt.text).map_err(|_| Invalid::Frame)?;
        params
            .as_object_mut()
            .ok_or(Invalid::Frame)?
            .remove("idempotencyKey");
        self.serial = self.serial.checked_add(1).ok_or(Invalid::Frame)?;
        let wire = format!("relay:work:{}", self.serial);
        self.active_wire = Some(wire.clone());
        self.state("running", out);
        out.push(Effect::Child(
            json!({"jsonrpc":"2.0","id":wire,"method":"session/prompt","params":params}),
        ));
        Ok(())
    }
    pub fn prompt(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if frame["jsonrpc"] != "2.0"
            || frame["method"] != "session/prompt"
            || frame.get("id").is_none_or(|id| !Requests::valid_id(id))
        {
            return Err(Invalid::Frame);
        }
        let id = &frame["id"];
        let params = &frame["params"];
        if params["sessionId"].as_str() != Some(&self.sid) {
            return Err(Invalid::Session);
        }
        if !params["prompt"].as_array().is_some_and(|p| !p.is_empty()) {
            return Ok(vec![Effect::Client(Self::rpc_error(
                id,
                "A prompt needs content.",
            ))]);
        }
        let key = match params.get("idempotencyKey") {
            None | Some(Value::Null) => None,
            Some(Value::String(key)) => Some(key.as_str()),
            _ => {
                return Ok(vec![Effect::Client(Self::rpc_error(
                    id,
                    "Invalid idempotency key.",
                ))])
            }
        };
        // Validate the complete future child frame, including the adapter's
        // longest request ID, before accepting/echoing native work.
        let mut provider_params = params.clone();
        provider_params
            .as_object_mut()
            .ok_or(Invalid::Frame)?
            .remove("idempotencyKey");
        let provider_frame = json!({"jsonrpc":"2.0","id":format!("relay:work:{}",u64::MAX),"method":"session/prompt","params":provider_params});
        if provider_frame.to_string().len() >= 4 * 1024 * 1024 {
            return Ok(vec![Effect::Client(Self::rpc_error(
                id,
                "This prompt exceeds the ACP frame limit.",
            ))]);
        }
        let admission=match self.turns.admit(Origin::Human,params.to_string(),key) {Ok(admission)=>admission,Err(_)=>return Ok(vec![Effect::Client(Self::rpc_error(id,"This prompt cannot be accepted; cancel current work or open a new Relay-enabled session."))])};
        // Only an actually accepted new human prompt resumes automatic work.
        // Invalid, rejected and idempotent retries leave Stop in force.
        if !matches!(admission, Admission::Existing(_)) {
            self.paused = false;
            self.accepted_prompts = self.accepted_prompts.saturating_add(1);
        }
        let mut out = vec![];
        let serial = match &admission {
            Admission::Start(p) => p.serial,
            Admission::Queued(s) | Admission::Existing(s) => *s,
        };
        if !matches!(admission, Admission::Existing(_)) {
            let prompt = Prompt {
                serial,
                origin: Origin::Human,
                text: params.to_string(),
            };
            self.echo(&prompt, &mut out)?;
        }
        // This is insertion into this live ACP conversation, not proof that
        // an owned provider has consumed a Core delivery.
        out.push(Effect::Client(
            json!({"jsonrpc":"2.0","id":id,"result":{"messageId":self.message_id(serial)}}),
        ));
        if let Admission::Start(prompt) = admission {
            self.start(&prompt, &mut out)?;
        }
        Ok(out)
    }
    pub fn relay(
        &mut self,
        ticket: &str,
        message_id: &str,
        text: &str,
    ) -> Result<Vec<Effect>, Invalid> {
        if ticket.is_empty()
            || ticket.len() > 256
            || message_id.is_empty()
            || message_id.len() > 256
        {
            return Err(Invalid::Frame);
        }
        if let Some(old) = self.tickets.get(ticket) {
            if old.message_id != message_id || old.text != text {
                return Err(Invalid::Frame);
            }
            return Ok(old
                .outcome
                .clone()
                .map(|outcome| Effect::Receipt {
                    ticket: ticket.into(),
                    outcome,
                })
                .into_iter()
                .collect());
        }
        if !self.relay_fits(text) {
            return Ok(vec![Effect::Receipt {
                ticket: ticket.into(),
                outcome: Delivery::NotSubmitted,
            }]);
        }
        let bytes = ticket.len() + message_id.len() + text.len();
        // Core owns durable replay protection. Keep only a bounded completed
        // receipt cache here; completed turns must never exhaust a live chat.
        while self.tickets.len() >= MAX_TICKETS
            || self.ticket_bytes.saturating_add(bytes) > MAX_TICKET_BYTES
        {
            let Some(key) = self
                .tickets
                .iter()
                .find(|(_, t)| t.outcome.is_some())
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(old) = self.tickets.remove(&key) {
                self.ticket_bytes = self
                    .ticket_bytes
                    .saturating_sub(key.len() + old.message_id.len() + old.text.len());
            }
        }
        if !self.can_relay() {
            self.tickets.insert(
                ticket.into(),
                Ticket {
                    message_id: message_id.into(),
                    text: text.into(),
                    outcome: Some(Delivery::NotSubmitted),
                },
            );
            self.ticket_bytes += bytes;
            return Ok(vec![Effect::Receipt {
                ticket: ticket.into(),
                outcome: Delivery::NotSubmitted,
            }]);
        }
        let params = json!({"sessionId":self.sid,"prompt":[{"type":"text","text":text}]});
        let admission =
            self.turns
                .admit(Origin::Relay(message_id.into()), params.to_string(), None);
        let mut out = vec![];
        let prompt = match admission {
            Ok(Admission::Start(prompt)) => prompt,
            Ok(Admission::Existing(_)) => return Err(Invalid::Unmatched),
            // The driver persisted Submitted but no bytes were handed over.
            // It must settle this ticket as confirmed non-submission.
            _ => {
                self.tickets.insert(
                    ticket.into(),
                    Ticket {
                        message_id: message_id.into(),
                        text: text.into(),
                        outcome: Some(Delivery::NotSubmitted),
                    },
                );
                self.ticket_bytes += bytes;
                return Ok(vec![Effect::Receipt {
                    ticket: ticket.into(),
                    outcome: Delivery::NotSubmitted,
                }]);
            }
        };
        self.tickets.insert(
            ticket.into(),
            Ticket {
                message_id: message_id.into(),
                text: text.into(),
                outcome: None,
            },
        );
        self.ticket_bytes += bytes;
        self.ticket = Some(ticket.into());
        self.echo(&prompt, &mut out)?;
        self.start(&prompt, &mut out)?;
        Ok(out)
    }
    pub fn child_update(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if frame["method"] != "session/update"
            || frame["params"]["sessionId"].as_str() != Some(&self.sid)
        {
            return Err(Invalid::Session);
        }
        if frame["params"]["update"]["sessionUpdate"] == "user_message_chunk" {
            return Ok(vec![]);
        } // Our exact inserted echo already represents it.
        let serial = self.turns.active().map(|p| p.serial).unwrap_or(0);
        let kind = frame["params"]["update"]["sessionUpdate"]
            .as_str()
            .ok_or(Invalid::Frame)?;
        if serial == 0 && matches!(kind, "agent_message_chunk" | "agent_thought_chunk") {
            return Ok(vec![]);
        }
        let stream = format!("relay-output-{serial}-{kind}");
        let mapped = match wire::update(&frame["params"], &self.sid, &stream) {
            Ok(mapped) => mapped,
            Err(wire::Invalid::Unsupported) => return Ok(vec![]),
            Err(_) => return Err(Invalid::Frame),
        };
        let mut out = vec![];
        self.emit(mapped["update"].clone(), true, &mut out);
        Ok(out)
    }
    pub fn child_request(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        let method = frame["method"].as_str().ok_or(Invalid::Frame)?;
        if !matches!(method, "session/request_permission" | "elicitation/create")
            || frame["params"]["sessionId"].as_str() != Some(&self.sid)
        {
            return Err(Invalid::Session);
        }
        let original = frame
            .get("id")
            .cloned()
            .filter(Requests::valid_id)
            .ok_or(Invalid::Frame)?;
        if matches!(
            self.turns.foreground(),
            Foreground::Cancelling | Foreground::Closed
        ) || self.turns.active().is_none()
        {
            return Ok(vec![Effect::Child(json!({"jsonrpc":"2.0","id":original,
                "error":{"code":-32800,"message":"The foreground request was cancelled."}}))]);
        }
        let active = self.turns.active().ok_or(Invalid::Unmatched)?.serial;
        let mut forward = frame.clone();
        if method == "session/request_permission" {
            forward["params"] =
                wire::permission(&frame["params"], &self.sid).map_err(|_| Invalid::Frame)?;
        }
        let mapped = self
            .requests
            .start(original, method, Some(&self.sid))
            .map_err(|_| Invalid::Frame)?;
        if self.turns.decision(active, &mapped).is_err() {
            let _ = self.requests.response(&json!(mapped));
            return Err(Invalid::Frame);
        }
        forward["id"] = json!(mapped);
        let mut out = vec![];
        self.state("requires_action", &mut out);
        out.push(Effect::Client(forward));
        Ok(out)
    }
    pub fn answer(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if frame.get("method").is_some()
            || frame.get("id").is_none()
            || (frame.get("result").is_some() == frame.get("error").is_some())
        {
            return Err(Invalid::Frame);
        }
        let id = frame["id"].as_str().ok_or(Invalid::Unmatched)?;
        let request = match self.requests.response(&frame["id"]) {
            Ok(request) => request,
            Err(_) => return Ok(vec![]),
        }; // A dismissed permission may reply late.
        if self.turns.answer(id).is_err() {
            return Ok(vec![]);
        }
        let mut forward = frame.clone();
        forward["id"] = request.original;
        let mut out = vec![Effect::Child(forward)];
        if self.turns.foreground() == Foreground::Running {
            self.state("running", &mut out);
        }
        Ok(out)
    }
    fn dismiss(&mut self, out: &mut Vec<Effect>) {
        for (wire, request) in self.requests.retire_session(&self.sid) {
            out.push(Effect::Client(
                json!({"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":wire}}),
            ));
            out.push(Effect::Child(json!({"jsonrpc":"2.0","id":request.original,"error":{"code":-32800,"message":"Request cancelled."}})));
        }
    }
    pub fn cancel(&mut self) -> Vec<Effect> {
        self.paused = true;
        let cancellation = self.turns.cancel();
        let mut out = vec![];
        self.dismiss(&mut out);
        // Queued messages stay in the visible conversation; the foreground
        // cancellation applies to their previously accepted work as well.
        if cancellation.active.is_some() {
            out.push(Effect::Child(
                json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.sid}}),
            ));
        } else {
            self.emit(
                json!({"sessionUpdate":"state_update","state":"idle","stopReason":"cancelled"}),
                false,
                &mut out,
            );
        }
        out
    }
    pub fn completed(&mut self, frame: &Value) -> Result<Vec<Effect>, Invalid> {
        if frame.get("method").is_some() || frame["id"].as_str() != self.active_wire.as_deref() {
            return Err(Invalid::Unmatched);
        }
        let active = self.turns.active().ok_or(Invalid::Unmatched)?.serial;
        let success = frame.get("error").is_none()
            && matches!(
                frame["result"]["stopReason"].as_str(),
                Some("end_turn" | "cancelled" | "refusal" | "max_tokens" | "max_turn_requests")
            );
        let reason = if success {
            frame["result"]["stopReason"]
                .as_str()
                .ok_or(Invalid::Frame)?
        } else {
            "cancelled"
        };
        let mut out = vec![];
        self.dismiss(&mut out);
        if let Some(ticket) = self.ticket.take() {
            let outcome = if success && reason != "cancelled" {
                Delivery::Inserted
            } else {
                Delivery::InDoubt
            };
            if let Some(record) = self.tickets.get_mut(&ticket) {
                record.outcome = Some(outcome.clone());
            }
            out.push(Effect::Receipt { ticket, outcome });
        }
        let completion = self.turns.finish(active).map_err(|_| Invalid::Unmatched)?;
        self.active_wire = None;
        let mut update = json!({"sessionUpdate":"state_update","state":"idle","stopReason":reason});
        if !success {
            update["error"] =
                json!({"code":-32000,"message":"The Devin turn did not confirm completion."});
        }
        self.emit(update, false, &mut out);
        if let Some(next) = completion.next {
            self.start(&next, &mut out)?;
        }
        Ok(out)
    }
    pub fn disconnected(&mut self) -> Vec<Effect> {
        self.turns.disconnected();
        let mut out = vec![];
        self.dismiss(&mut out);
        if let Some(ticket) = self.ticket.take() {
            if let Some(record) = self.tickets.get_mut(&ticket) {
                record.outcome = Some(Delivery::InDoubt);
            }
            out.push(Effect::Receipt {
                ticket,
                outcome: Delivery::InDoubt,
            });
        }
        self.active_wire = None;
        self.emit(json!({"sessionUpdate":"state_update","state":"idle","stopReason":"cancelled","error":{"code":-32000,"message":"The owned Devin connection closed."}}),false,&mut out);
        out
    }
    pub fn replay(&self) -> Result<Vec<Effect>, Invalid> {
        self.history
            .as_ref()
            .map(|h| h.iter().cloned().map(Effect::Client).collect())
            .ok_or(Invalid::Closed)
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
