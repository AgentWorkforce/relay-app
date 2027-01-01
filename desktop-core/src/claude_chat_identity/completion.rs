//! Durable metadata for a native call's outcome and its separate completion notice.
//!
//! This is not a send queue. Dispatch can begin once only, after the caller's
//! authority checks. Neither recovery nor notice retries repeat the Relay send.
//! The caller must freshly fence the exact native destination before each notice.
use super::{evidence::Witness, registry::Scope};
#[cfg(test)]
use agent_relay_node::platform::fs as private_fs;
use agent_relay_node::relay::inject::InjectOutcome;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, path::PathBuf, sync::Mutex};

mod storage;
use storage::save;

const VERIFY_MS: u64 = 30_000;
const RETAIN_MS: u64 = 10 * 60_000;
const MAX_RECORDS: usize = 256;
// Read compatibility for journals written before native notices became single-attempt.
const MAX_NOTICE_ATTEMPTS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    Unavailable,
    Invalid,
    Capacity,
    Unknown,
    ScopeMismatch,
    State,
    Expired,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Unavailable => "Native call journal unavailable.",
            Self::Invalid => "Invalid native call journal metadata.",
            Self::Capacity => "Native call journal capacity reached.",
            Self::Unknown => "Native call unavailable.",
            Self::ScopeMismatch => "Native call unavailable.",
            Self::State => "Native call transition unavailable.",
            Self::Expired => "Native call completion expired.",
        })
    }
}

impl std::error::Error for Error {}

/// Owns an exclusive process-lifetime lock. A second Core cannot concurrently
/// recover an in-flight operation. The journal is synchronous; use a bounded
/// blocking worker when calling it from an async request path.
pub(crate) struct Journal {
    path: PathBuf,
    _lock: File,
    incarnation: [u8; 32],
    inner: Mutex<Inner>,
}

struct Inner {
    state: State,
    failed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    v: u8,
    records: BTreeMap<String, Record>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    scope: String,
    created_ms: u64,
    retain_until_ms: u64,
    stage: Stage,
    witness: Option<CallIds>,
    result: Option<Value>,
    notice: Notice,
    attempts: u32,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum Stage {
    Pending,
    NoDispatch { reason: String },
    Dispatching,
    Result,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum Notice {
    None,
    Ready,
    Attempting,
    // Legacy serialized state only; never grants another notice attempt.
    Retry { not_before_ms: u64 },
    Delivered,
    Refused,
    InDoubt,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CallIds {
    tool_use_id: String,
    request_id: String,
    call_id: String,
}

/// An attempt can only be made after its durable Attempting transition. Not
/// Clone/Serialize: a stale settlement cannot complete a later attempt.
pub(crate) struct NoticeAttempt {
    digest: String,
    number: u32,
    incarnation: [u8; 32],
    key: String,
    text: String,
}

impl NoticeAttempt {
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Journal {
    pub fn register(&self, digest: [u8; 32], scope: &Scope, now_ms: u64) -> Result<(), Error> {
        let scope = scope_id(scope)?;
        self.change(|state| {
            let key = correlation_id(&digest);
            if state.records.contains_key(&key) {
                return Err(Error::State);
            }
            for record in state.records.values_mut() {
                if record.stage == Stage::Pending
                    && now_ms >= record.created_ms.saturating_add(VERIFY_MS)
                {
                    record.stage = Stage::NoDispatch {
                        reason: "verification_expired".into(),
                    };
                }
            }
            // Only expired, settled records can be removed. A slow in-flight
            // send/notice is never evicted to make room for a new operation.
            state
                .records
                .retain(|_, record| now_ms <= record.retain_until_ms || !settled(record));
            if state.records.len() >= MAX_RECORDS {
                return Err(Error::Capacity);
            }
            state.records.insert(
                key,
                Record {
                    scope,
                    created_ms: now_ms,
                    retain_until_ms: now_ms.saturating_add(RETAIN_MS),
                    stage: Stage::Pending,
                    witness: None,
                    result: None,
                    notice: Notice::None,
                    attempts: 0,
                },
            );
            Ok(())
        })
    }

    /// Use fixed diagnostic codes, never upstream errors/transcript content.
    pub fn terminal_no_dispatch(
        &self,
        digest: [u8; 32],
        reason: &str,
        now_ms: u64,
    ) -> Result<(), Error> {
        if !reason_code(reason) {
            return Err(Error::Invalid);
        }
        self.change(|state| {
            let record = record_mut(state, &digest)?;
            if record.stage != Stage::Pending {
                return Err(Error::State);
            }
            record.stage = Stage::NoDispatch {
                reason: reason.into(),
            };
            record.retain_until_ms = now_ms.saturating_add(RETAIN_MS);
            Ok(())
        })
    }

    /// Supervised worker failure uses the same conservative barriers as process
    /// recovery. This can settle uncertainty, never reopen a send opportunity.
    pub fn interrupted(&self, digest: [u8; 32], now_ms: u64) -> Result<(), Error> {
        self.change(|state| {
            let record = record_mut(state, &digest)?;
            match record.stage {
                Stage::Pending => {
                    record.stage = Stage::NoDispatch {
                        reason: "verification_interrupted".into(),
                    };
                    record.retain_until_ms = now_ms.saturating_add(RETAIN_MS);
                }
                Stage::Dispatching => {
                    record.stage = Stage::Result;
                    record.result = Some(json!({"state":"unconfirmed"}));
                    record.notice = Notice::Ready;
                    record.retain_until_ms = now_ms.saturating_add(RETAIN_MS);
                }
                _ => {}
            }
            if record.notice == Notice::Attempting {
                record.notice = Notice::InDoubt;
            }
            Ok(())
        })
    }

    /// Durably consumes the send opportunity. All admission/authority checks
    /// must still be made by the caller immediately before its actual send.
    pub fn begin_dispatch(
        &self,
        digest: [u8; 32],
        witness: &Witness,
        now_ms: u64,
    ) -> Result<(), Error> {
        let ids = CallIds::from_witness(witness)?;
        self.change(|state| {
            let record = record_mut(state, &digest)?;
            if record.stage != Stage::Pending {
                return Err(Error::State);
            }
            if now_ms < record.created_ms || now_ms - record.created_ms >= VERIFY_MS {
                return Err(Error::Expired);
            }
            record.stage = Stage::Dispatching;
            record.witness = Some(ids);
            Ok(())
        })
    }

    /// The result barrier is independent of the verification deadline. Only
    /// bounded scalar metadata is saved; raw errors, text and arguments never are.
    pub fn record_result(&self, digest: [u8; 32], value: &Value, now_ms: u64) -> Result<(), Error> {
        let result = safe_result(value);
        if value.get("state").and_then(Value::as_str) == Some("completed")
            && result.get("state").and_then(Value::as_str) != Some("completed")
        {
            let correlation_hash = correlation_id(&Sha256::digest(digest).into());
            agent_relay_node::relay::diagnostics::write(format_args!(
                "[claude-native] dispatch phase=ok_malformed_result kind=completed_shape reason=invalid_completed_receipt correlation_hash={correlation_hash}"
            ));
        }

        self.change(|state| {
            let record = record_mut(state, &digest)?;
            if record.stage != Stage::Dispatching {
                return Err(Error::State);
            }
            record.result = Some(result);
            record.stage = Stage::Result;
            record.notice = Notice::Ready;
            record.retain_until_ms = now_ms.saturating_add(RETAIN_MS);
            Ok(())
        })
    }

    /// This does not authorize injection. Caller must recheck its verified
    /// helper, account, provider, registration and exact session first.
    pub fn begin_notice(&self, digest: [u8; 32], now_ms: u64) -> Result<NoticeAttempt, Error> {
        self.change(|state| {
            let record = record_mut(state, &digest)?;
            if record.stage != Stage::Result {
                return Err(Error::State);
            }
            if now_ms > record.retain_until_ms {
                return Err(Error::Expired);
            }
            // The pinned Claude adapter's Retry includes lost acceptance receipts.
            // It supplies no trustworthy non-submission certificate: one attempt only.
            if record.notice != Notice::Ready || record.attempts != 0 {
                return Err(Error::State);
            }
            record.attempts += 1;
            record.notice = Notice::Attempting;
            let key = correlation_id(&digest);
            Ok(NoticeAttempt {
                digest: key.clone(),
                number: record.attempts,
                incarnation: self.incarnation,
                key: format!("native-chat-completion-v1-{key}-{}", record.attempts),
                text: format_notice(&view(&key, record)),
            })
        })
    }

    pub fn settle_notice(
        &self,
        attempt: NoticeAttempt,
        outcome: &InjectOutcome,
        _now_ms: u64,
    ) -> Result<(), Error> {
        if attempt.incarnation != self.incarnation {
            return Err(Error::State);
        }
        self.change(|state| {
            let record = state
                .records
                .get_mut(&attempt.digest)
                .ok_or(Error::Unknown)?;
            if record.notice != Notice::Attempting || record.attempts != attempt.number {
                return Err(Error::State);
            }
            record.notice = match outcome {
                InjectOutcome::Delivered => Notice::Delivered,
                InjectOutcome::Refused(_) => Notice::Refused,
                // Claude's Retry does not certify non-submission. Neither it nor
                // queue/unknown outcomes authorize another completion turn.
                _ => Notice::InDoubt,
            };
            Ok(())
        })
    }

    /// A digest is only a lookup capability. The caller authenticates the helper
    /// and current scope; this check also prevents cross-account recovery reads.
    /// Generation changes permit read recovery, never dispatch or notice replay.
    pub fn status(
        &self,
        digest: [u8; 32],
        current_scope: &Scope,
        now_ms: u64,
    ) -> Result<Value, Error> {
        let scope = scope_id(current_scope)?;
        self.change(|state| {
            let key = correlation_id(&digest);
            let record = state.records.get_mut(&key).ok_or(Error::Unknown)?;
            if record.scope != scope {
                return Err(Error::ScopeMismatch);
            }
            if record.stage == Stage::Pending
                && now_ms >= record.created_ms.saturating_add(VERIFY_MS)
            {
                record.stage = Stage::NoDispatch {
                    reason: "verification_expired".into(),
                };
                record.retain_until_ms = now_ms.saturating_add(RETAIN_MS);
            }
            Ok(view(&key, record))
        })
    }

    fn change<T>(&self, apply: impl FnOnce(&mut State) -> Result<T, Error>) -> Result<T, Error> {
        let mut inner = self.inner.lock().map_err(|_| Error::Unavailable)?;
        if inner.failed {
            return Err(Error::Unavailable);
        }
        let mut next = inner.state.clone();
        let value = apply(&mut next)?;
        if let Err(error) = save(&self.path, &next) {
            // A failed sync may have followed a successful rename. Do not risk
            // another effect using a stale in-memory view of its barrier.
            inner.failed = true;
            return Err(error);
        }
        inner.state = next;
        Ok(value)
    }
}

pub(crate) fn correlation_id(digest: &[u8; 32]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn format_notice(status: &Value) -> String {
    format!("[Agent Relay native tool completion]\n{status}\nMatch this completion only to its correlation_id and native tool_use_id/request_id/call_id. Do not repeat the original send_relay_message call.")
}

fn record_mut<'a>(state: &'a mut State, digest: &[u8; 32]) -> Result<&'a mut Record, Error> {
    state
        .records
        .get_mut(&correlation_id(digest))
        .ok_or(Error::Unknown)
}

fn scope_id(scope: &Scope) -> Result<String, Error> {
    let fields = [
        &scope.site,
        &scope.user,
        &scope.workspace,
        &scope.provider_account,
    ];
    if fields
        .iter()
        .any(|field| field.is_empty() || field.len() > 2048 || field.chars().any(char::is_control))
    {
        return Err(Error::Invalid);
    }
    let bytes = serde_json::to_vec(&fields).map_err(|_| Error::Invalid)?;
    Ok(correlation_id(&Sha256::digest(bytes).into()))
}

impl CallIds {
    fn from_witness(witness: &Witness) -> Result<Self, Error> {
        if [&witness.tool_use_id, &witness.request_id, &witness.call_id]
            .iter()
            .any(|id| !safe_id(id))
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            tool_use_id: witness.tool_use_id.clone(),
            request_id: witness.request_id.clone(),
            call_id: witness.call_id.clone(),
        })
    }
}

fn safe_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn reason_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn safe_result(value: &Value) -> Value {
    if value.get("state").and_then(Value::as_str) != Some("completed") {
        return json!({"state":"unconfirmed"});
    }
    let mut result = json!({"state":"completed"});
    for key in ["from", "to", "message_id"] {
        let Some(id) = value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| safe_id(s))
        else {
            return json!({"state":"unconfirmed"});
        };
        result[key] = Value::String(id.into());
    }
    result
}

fn view(key: &str, record: &Record) -> Value {
    let mut value = json!({"v":1,"correlation_id":key});
    match &record.stage {
        Stage::Pending => value["state"] = "pending".into(),
        Stage::NoDispatch { reason } => {
            value["state"] = "not_sent".into();
            value["reason"] = reason.as_str().into();
        }
        Stage::Dispatching => value["state"] = "dispatching".into(),
        Stage::Result => {
            value["state"] = record
                .result
                .as_ref()
                .and_then(|v| v.get("state"))
                .cloned()
                .unwrap_or("unconfirmed".into());
            value["result"] = record
                .result
                .clone()
                .unwrap_or(json!({"state":"unconfirmed"}));
        }
    }
    if let Some(witness) = &record.witness {
        value["native_call"] = json!({"tool_use_id":witness.tool_use_id,"request_id":witness.request_id,"call_id":witness.call_id});
        value["notice"] = json!({"state":match record.notice {
            Notice::None => "none", Notice::Ready => "ready", Notice::Attempting => "attempting",
            Notice::Retry { .. } => "retry", Notice::Delivered => "delivered",
            Notice::Refused => "refused", Notice::InDoubt => "in_doubt",
        },"attempts":record.attempts});
    }
    value
}

fn settled(record: &Record) -> bool {
    matches!(record.stage, Stage::NoDispatch { .. })
        || (record.stage == Stage::Result && !matches!(record.notice, Notice::Attempting))
}

#[cfg(test)]
mod tests;
