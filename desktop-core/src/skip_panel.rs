//! The Skip panel: the signed-in person's General conversation with the
//! cloud Skip lead, through exactly three hosted relay tools and nothing
//! else: `read_relay_conversation` (agent Skip, paged), `send_relay_message`
//! (as the person, with an idempotency key) and `get_relay_message_status`.
//! The older `chat.*` methods (`crate::cloud_chat`) are not used.
//!
//! - **Owner.** Every call is the signed-in person's, for the pinned site,
//!   workspace and account (`Account::hosted_tool`). The conversation is
//!   saved per owner under `<app data>/SkipPanel/`; another owner's file is
//!   deleted as soon as a different owner is seen.
//! - **Access.** Nothing is shown until a read of the conversation succeeds
//!   for this owner, an empty one included. The read names the relay
//!   identity it answered as (`you`); a later read as anyone else starts the
//!   saved conversation over, so one identity's messages never show as
//!   another's. A refused read (403) deletes
//!   what was saved and shows nothing until a read succeeds again.
//! - **Outbox.** A message is saved before it is sent and keeps one
//!   idempotency key for every try. A try with no clear answer is tried
//!   again on the next refresh with the same key, so it is never sent twice.
//! - **Status.** A send alone only says Agent Relay accepted it; receipts
//!   from `get_relay_message_status` say delivered, read or failed, and a
//!   reply from Skip after it says replied.
//! - **Gate.** Off unless `AGENT_RELAY_SKIP_CHAT` is on, or the setting is
//!   when the environment does not say.

use crate::contract::method;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::contract::{answer, NoParams};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

mod status;
#[cfg(test)]
mod tests;

pub use status::status_of;

/// Turns the panel on (`1`, `true`) or off (`0`, `false`) whatever the
/// setting says.
pub const ENVIRONMENT_KEY: &str = "AGENT_RELAY_SKIP_CHAT";
/// The Skip lead's relay name or address, when it is not `skip`.
pub const LEAD_ENVIRONMENT_KEY: &str = "SKIP_LEAD_ADDRESS";
pub const DEFAULT_LEAD: &str = "skip";
/// `<app data>/SkipPanel/<sha256(site|workspace|account)>.json`.
pub const DIR: &str = "SkipPanel";
/// `<app data>/skip-panel.json`: `{"enabled": bool}`.
pub const SETTING_FILE: &str = "skip-panel.json";
/// Messages per read; the most the hosted tool returns.
const PAGE: u32 = 30;
/// Messages kept on disk.
const KEPT: usize = 500;
pub const TEXT_CHARS: usize = 12_000;
/// The person's latest messages whose receipts each refresh looks up.
const STATUS_CHECKS: usize = 8;

pub const NOTICE_UNREACHABLE: &str = "Skip could not be reached. Showing the last messages loaded.";
pub const NOTICE_SIGN_IN: &str = "Sign in to Agent Relay again to talk to Skip.";
pub const NOTICE_REFUSED: &str = "Agent Relay did not allow this account to read its Skip conversation.";
pub const NOTICE_UNAVAILABLE: &str = "This Agent Relay site does not offer Skip.";
pub const NOTICE_WAIT_FOR_ACCESS: &str = "Skip can be messaged once your conversation has loaded.";

/// Whose conversation it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub site_url: String,
    pub workspace_id: String,
    pub account_id: String,
}

impl Owner {
    fn key(&self) -> String {
        Sha256::digest(
            format!("{}|{}|{}", self.site_url, self.workspace_id, self.account_id).as_bytes(),
        )
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
    }
}

/// Why a hosted tool call has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolError {
    /// The desktop's sign-in is gone or no longer accepted.
    SignedOut,
    /// Someone else signed in while the call was out.
    OwnerChanged,
    /// The hosted server refused this person (401/403).
    Refused,
    /// The site has no hosted relay tools (404).
    Absent,
    /// No clear answer: the call may or may not have taken effect.
    Unreachable,
    /// The tool answered with an error.
    Failed(String),
}

/// Who the panel acts as and how it reaches the hosted tools: the account
/// in a running core, a fake in tests.
pub trait Host: Send + Sync {
    fn owner(&self) -> Option<Owner>;
    fn tool<'a>(
        &'a self,
        owner: &'a Owner,
        name: &'a str,
        arguments: Value,
    ) -> BoxFuture<'a, Result<Value, ToolError>>;
}

/// The running core's account, held weakly: the account keeps the panel.
struct AccountHost(Weak<crate::account::Account>);

impl Host for AccountHost {
    fn owner(&self) -> Option<Owner> {
        self.0.upgrade()?.skip_owner()
    }

    fn tool<'a>(
        &'a self,
        owner: &'a Owner,
        name: &'a str,
        arguments: Value,
    ) -> BoxFuture<'a, Result<Value, ToolError>> {
        Box::pin(async move {
            let account = self.0.upgrade().ok_or(ToolError::SignedOut)?;
            account.hosted_tool(owner, name, arguments).await
        })
    }
}

/// What is saved for one owner.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// A read succeeded for this owner.
    granted: bool,
    /// The relay identity the reads answered as.
    you: Option<String>,
    refused: bool,
    unavailable: bool,
    messages: Vec<SkipMessage>,
    /// The `before` for the next older page; `None` when there is none.
    earlier: Option<String>,
    outbox: Vec<SkipOutgoing>,
    /// Receipts' word on the person's messages, by message id.
    statuses: BTreeMap<String, SkipStatus>,
    /// The message each delivered client id became.
    sent: BTreeMap<String, String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Setting {
    enabled: bool,
}

/// Whether the panel is on: the environment when it says, else the setting.
pub fn enabled(environment: Option<&str>, setting: bool) -> bool {
    match environment.map(|value| value.trim().to_ascii_lowercase()) {
        Some(value) if value == "1" || value == "true" => true,
        Some(value) if value == "0" || value == "false" => false,
        _ => setting,
    }
}

fn environment_decides(environment: Option<&str>) -> bool {
    enabled(environment, false) == enabled(environment, true)
        && environment.is_some_and(|value| !value.trim().is_empty())
}

pub struct SkipPanel {
    app_data_dir: PathBuf,
    environment: Option<String>,
    lead: String,
    host: Arc<dyn Host>,
    /// Held only while a file is read, changed and written.
    files: Mutex<()>,
    /// Client ids with a send out now.
    in_flight: Mutex<HashSet<String>>,
}

impl SkipPanel {
    pub fn new(
        app_data_dir: &Path,
        environment: Option<String>,
        lead: Option<String>,
        host: Arc<dyn Host>,
    ) -> Self {
        let lead = lead
            .map(|lead| lead.trim().to_string())
            .filter(|lead| !lead.is_empty())
            .unwrap_or_else(|| DEFAULT_LEAD.to_string());
        Self {
            app_data_dir: app_data_dir.to_path_buf(),
            environment,
            lead,
            host,
            files: Mutex::new(()),
            in_flight: Mutex::new(HashSet::new()),
        }
    }

    fn setting_path(&self) -> PathBuf {
        self.app_data_dir.join(SETTING_FILE)
    }

    fn is_enabled(&self) -> bool {
        let setting = fs::read(self.setting_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Setting>(&bytes).ok())
            .unwrap_or_default();
        enabled(self.environment.as_deref(), setting.enabled)
    }

    fn path(&self, owner: &Owner) -> PathBuf {
        self.app_data_dir
            .join(DIR)
            .join(format!("{}.json", owner.key()))
    }

    /// Loads `owner`'s file, applies `change`, saves it, and deletes every
    /// other owner's file.
    fn edit<R>(&self, owner: &Owner, change: impl FnOnce(&mut Saved) -> R) -> R {
        let _guard = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path(owner);
        let mut saved = load(&path);
        let result = change(&mut saved);
        saved.messages.sort_by(|a, b| order(&a.message_id, &b.message_id));
        saved.messages.dedup_by(|a, b| a.message_id == b.message_id);
        if saved.messages.len() > KEPT {
            let drop = saved.messages.len() - KEPT;
            saved.messages.drain(..drop);
            saved.earlier = saved.messages.first().map(|m| m.message_id.clone());
        }
        let ids: HashSet<&str> = saved.messages.iter().map(|m| m.message_id.as_str()).collect();
        saved.statuses.retain(|id, _| ids.contains(id.as_str()));
        store(&path, &saved);
        forget_others(&self.app_data_dir.join(DIR), &path);
        result
    }

    fn view(&self, owner: &Owner) -> Saved {
        let _guard = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path(owner);
        forget_others(&self.app_data_dir.join(DIR), &path);
        load(&path)
    }

    /// The panel as saved, without asking Agent Relay.
    pub fn state(&self) -> SkipPanelState {
        self.state_with(None)
    }

    fn state_with(&self, notice: Option<&str>) -> SkipPanelState {
        let enabled = self.is_enabled();
        let by_environment = environment_decides(self.environment.as_deref());
        let empty = |access, notice: Option<&str>| SkipPanelState {
            enabled,
            enabled_by_environment: by_environment,
            access,
            notice: notice.map(str::to_string),
            messages: Vec::new(),
            has_earlier: false,
            outbox: Vec::new(),
        };
        if !enabled {
            return empty(SkipAccess::Off, None);
        }
        let Some(owner) = self.host.owner() else {
            return empty(SkipAccess::SignedOut, None);
        };
        let saved = self.view(&owner);
        if saved.refused {
            return empty(SkipAccess::Refused, Some(notice.unwrap_or(NOTICE_REFUSED)));
        }
        if saved.unavailable {
            return empty(SkipAccess::Unavailable, Some(NOTICE_UNAVAILABLE));
        }
        if !saved.granted {
            return SkipPanelState {
                outbox: saved.outbox,
                ..empty(SkipAccess::Pending, notice)
            };
        }
        SkipPanelState {
            enabled,
            enabled_by_environment: by_environment,
            access: SkipAccess::Granted,
            notice: notice.map(str::to_string),
            messages: with_statuses(&saved),
            has_earlier: saved.earlier.is_some(),
            outbox: saved.outbox,
        }
    }

    pub fn set_enabled(&self, on: bool) -> Result<SkipPanelState, RpcError> {
        let path = self.setting_path();
        let bytes = serde_json::to_vec(&Setting { enabled: on })
            .map_err(|_| RpcError::new(ErrorKind::StoreFailed, "The setting could not be saved."))?;
        write_atomic(&path, &bytes)
            .map_err(|_| RpcError::new(ErrorKind::StoreFailed, "The setting could not be saved."))?;
        Ok(self.state())
    }

    /// Reads the latest page, retries what is waiting in the outbox, and
    /// looks up receipts for the person's latest messages.
    pub async fn refresh(&self) -> SkipPanelState {
        if !self.is_enabled() {
            return self.state();
        }
        let Some(owner) = self.host.owner() else {
            return self.state();
        };
        let read = self
            .host
            .tool(&owner, "read_relay_conversation", json!({"agent": self.lead, "limit": PAGE}))
            .await;
        let notice = match read {
            Ok(page) if Page::parse(&page).you.is_none() => {
                let _ = page;
                Some(NOTICE_UNREACHABLE.to_string())
            }
            Ok(page) => {
                let page = Page::parse(&page);
                self.edit(&owner, |saved| {
                    if saved.you.is_some() && saved.you != page.you {
                        *saved = Saved {
                            outbox: std::mem::take(&mut saved.outbox),
                            ..Saved::default()
                        };
                    }
                    saved.you = page.you.clone();
                    saved.granted = true;
                    saved.refused = false;
                    saved.unavailable = false;
                    let known: HashSet<&str> =
                        saved.messages.iter().map(|m| m.message_id.as_str()).collect();
                    let overlaps = page.messages.iter().any(|m| known.contains(m.message_id.as_str()));
                    // A page that does not meet what is saved leaves a gap:
                    // start again from it.
                    if saved.messages.is_empty() || (!overlaps && page.earlier.is_some()) {
                        saved.messages = page.messages;
                        saved.earlier = page.earlier;
                    } else {
                        saved.messages.extend(page.messages);
                    }
                });
                None
            }
            Err(error) => self.failed(&owner, &error),
        };
        if notice.is_none() {
            self.retry_waiting(&owner).await;
            self.check_receipts(&owner).await;
        }
        self.state_with(notice.as_deref())
    }

    /// The page before the first message shown.
    pub async fn earlier(&self) -> SkipPanelState {
        let Some(owner) = self.host.owner().filter(|_| self.is_enabled()) else {
            return self.state();
        };
        let saved = self.view(&owner);
        let (true, Some(before)) = (saved.granted, saved.earlier) else {
            return self.state();
        };
        let read = self
            .host
            .tool(
                &owner,
                "read_relay_conversation",
                json!({"agent": self.lead, "limit": PAGE, "before": before}),
            )
            .await;
        let notice = match read {
            Ok(page) => {
                let page = Page::parse(&page);
                if page.you.is_none() || page.you != saved_you(&self.view(&owner)) {
                    return self.state_with(Some(NOTICE_UNREACHABLE));
                }
                self.edit(&owner, |saved| {
                    saved.earlier = page.earlier;
                    saved.messages.extend(page.messages);
                });
                None
            }
            Err(error) => self.failed(&owner, &error),
        };
        self.state_with(notice.as_deref())
    }

    /// Saves `text` in the outbox under `client_id`, then sends it.
    pub async fn send(&self, text: &str, client_id: &str) -> Result<SkipPanelState, RpcError> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > TEXT_CHARS {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                "A message to Skip is 1 to 12,000 characters.",
            ));
        }
        if !valid_client_id(client_id) {
            return Err(RpcError::new(ErrorKind::InvalidParams, "client_id is malformed."));
        }
        let owner = self.ready_owner()?;
        let now = agent_relay_node::relay::state::now_ms();
        let fresh = self.edit(&owner, |saved| {
            if saved.sent.contains_key(client_id)
                || saved.outbox.iter().any(|o| o.client_id == client_id)
            {
                return false;
            }
            saved.outbox.push(SkipOutgoing {
                client_id: client_id.to_string(),
                text: text.to_string(),
                created_ms: now,
                state: SkipOutgoingState::Sending,
                error: None,
            });
            true
        });
        let notice = if fresh {
            self.deliver(&owner, client_id).await
        } else {
            None
        };
        Ok(self.state_with(notice.as_deref()))
    }

    /// Sends a waiting or refused message again, with its first key.
    pub async fn retry(&self, client_id: &str) -> Result<SkipPanelState, RpcError> {
        let owner = self.ready_owner()?;
        let found = self.edit(&owner, |saved| {
            saved
                .outbox
                .iter_mut()
                .find(|o| o.client_id == client_id)
                .map(|o| {
                    if o.state != SkipOutgoingState::Sending {
                        o.state = SkipOutgoingState::Sending;
                        o.error = None;
                    }
                })
                .is_some()
        });
        if !found {
            return Err(RpcError::new(ErrorKind::NotFound, "That message is no longer waiting."));
        }
        let notice = self.deliver(&owner, client_id).await;
        Ok(self.state_with(notice.as_deref()))
    }

    /// Drops a message that is not being sent now.
    pub fn discard(&self, client_id: &str) -> Result<SkipPanelState, RpcError> {
        let owner = self
            .host
            .owner()
            .ok_or_else(|| RpcError::new(ErrorKind::NotSignedIn, NOTICE_SIGN_IN))?;
        if self.is_sending(client_id) {
            return Err(RpcError::new(ErrorKind::Conflict, "That message is being sent."));
        }
        self.edit(&owner, |saved| saved.outbox.retain(|o| o.client_id != client_id));
        Ok(self.state())
    }

    fn ready_owner(&self) -> Result<Owner, RpcError> {
        if !self.is_enabled() {
            return Err(RpcError::new(ErrorKind::Refused, "The Skip panel is turned off."));
        }
        let owner = self
            .host
            .owner()
            .ok_or_else(|| RpcError::new(ErrorKind::NotSignedIn, NOTICE_SIGN_IN))?;
        let saved = self.view(&owner);
        if !saved.granted || saved.refused {
            return Err(RpcError::new(ErrorKind::Refused, NOTICE_WAIT_FOR_ACCESS));
        }
        Ok(owner)
    }

    fn is_sending(&self, client_id: &str) -> bool {
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(client_id)
    }

    /// One try of the outbox entry `client_id`. Returns a notice when it
    /// fell short.
    async fn deliver(&self, owner: &Owner, client_id: &str) -> Option<String> {
        if !self
            .in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(client_id.to_string())
        {
            return None;
        }
        let entry = self
            .view(owner)
            .outbox
            .into_iter()
            .find(|o| o.client_id == client_id);
        let notice = match entry {
            None => None,
            Some(entry) => {
                let sent = self
                    .host
                    .tool(
                        owner,
                        "send_relay_message",
                        json!({
                            "to": self.lead,
                            "text": entry.text,
                            "as_person": true,
                            "idempotency_key": idempotency_key(client_id),
                        }),
                    )
                    .await;
                self.settle(owner, &entry, sent)
            }
        };
        self.in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(client_id);
        notice
    }

    fn settle(
        &self,
        owner: &Owner,
        entry: &SkipOutgoing,
        sent: Result<Value, ToolError>,
    ) -> Option<String> {
        let mark = |state: SkipOutgoingState, error: Option<&str>| {
            self.edit(owner, |saved| {
                if let Some(o) = saved.outbox.iter_mut().find(|o| o.client_id == entry.client_id) {
                    o.state = state;
                    o.error = error.map(str::to_string);
                }
            })
        };
        match sent {
            Ok(answer) => {
                let message_id = answer["message_id"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| answer["message_id"].as_u64().map(|id| id.to_string()));
                let created_at = chrono::Utc::now()
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                self.edit(owner, |saved| {
                    saved.outbox.retain(|o| o.client_id != entry.client_id);
                    if let Some(id) = message_id {
                        saved.sent.insert(entry.client_id.clone(), id.clone());
                        saved.statuses.entry(id.clone()).or_insert(SkipStatus::Accepted);
                        if !saved.messages.iter().any(|m| m.message_id == id) {
                            saved.messages.push(SkipMessage {
                                message_id: id,
                                mine: true,
                                sender: String::new(),
                                text: entry.text.clone(),
                                created_at,
                                thread_id: None,
                                status: None,
                            });
                        }
                    }
                });
                None
            }
            Err(ToolError::Failed(message)) => {
                mark(SkipOutgoingState::Failed, Some(&message));
                Some(message)
            }
            Err(ToolError::Refused) => {
                mark(SkipOutgoingState::Failed, Some(NOTICE_REFUSED));
                self.refuse(owner);
                Some(NOTICE_REFUSED.to_string())
            }
            Err(ToolError::Absent) => {
                mark(SkipOutgoingState::Failed, Some(NOTICE_UNAVAILABLE));
                Some(NOTICE_UNAVAILABLE.to_string())
            }
            Err(ToolError::SignedOut) => {
                mark(SkipOutgoingState::Retrying, None);
                Some(NOTICE_SIGN_IN.to_string())
            }
            Err(ToolError::OwnerChanged) => {
                mark(SkipOutgoingState::Retrying, None);
                None
            }
            Err(ToolError::Unreachable) => {
                mark(SkipOutgoingState::Retrying, None);
                Some(NOTICE_UNREACHABLE.to_string())
            }
        }
    }

    /// A read fell short: what to tell the person.
    fn failed(&self, owner: &Owner, error: &ToolError) -> Option<String> {
        Some(
            match error {
                ToolError::Refused => {
                    self.refuse(owner);
                    NOTICE_REFUSED
                }
                ToolError::Absent => {
                    self.edit(owner, |saved| saved.unavailable = true);
                    NOTICE_UNAVAILABLE
                }
                ToolError::SignedOut => NOTICE_SIGN_IN,
                ToolError::OwnerChanged => return None,
                ToolError::Unreachable | ToolError::Failed(_) => NOTICE_UNREACHABLE,
            }
            .to_string(),
        )
    }

    /// This person may not read: nothing saved is kept but the outbox.
    fn refuse(&self, owner: &Owner) {
        self.edit(owner, |saved| {
            *saved = Saved {
                refused: true,
                outbox: std::mem::take(&mut saved.outbox),
                ..Saved::default()
            };
        });
    }

    async fn retry_waiting(&self, owner: &Owner) {
        let waiting: Vec<String> = self
            .view(owner)
            .outbox
            .into_iter()
            // A `sending` entry not in flight was cut off (the core stopped
            // mid-send); it goes again with its key.
            .filter(|o| {
                o.state == SkipOutgoingState::Retrying
                    || (o.state == SkipOutgoingState::Sending && !self.is_sending(&o.client_id))
            })
            .map(|o| o.client_id)
            .collect();
        for client_id in waiting {
            self.deliver(owner, &client_id).await;
        }
    }

    async fn check_receipts(&self, owner: &Owner) {
        let saved = self.view(owner);
        let shown = with_statuses(&saved);
        let open: Vec<String> = shown
            .iter()
            .rev()
            .filter(|m| m.mine)
            .take(STATUS_CHECKS)
            .filter(|m| {
                !matches!(
                    m.status,
                    Some(SkipStatus::Read | SkipStatus::Replied | SkipStatus::Failed)
                )
            })
            .map(|m| m.message_id.clone())
            .collect();
        for message_id in open {
            let answer = self
                .host
                .tool(
                    owner,
                    "get_relay_message_status",
                    json!({"message_id": message_id, "as_person": true}),
                )
                .await;
            let Ok(answer) = answer else {
                // Status is best effort; a refusal here is not a read refusal.
                continue;
            };
            let found = status_of(&answer);
            self.edit(owner, |saved| {
                let kept = saved.statuses.entry(message_id).or_insert(SkipStatus::Accepted);
                *kept = status::later(*kept, found);
            });
        }
    }
}

/// The saved messages with each of the person's carrying its status: replied
/// once Skip wrote after it, else what its receipts said.
fn with_statuses(saved: &Saved) -> Vec<SkipMessage> {
    let mut replied = false;
    let mut shown: Vec<SkipMessage> = saved
        .messages
        .iter()
        .rev()
        .map(|message| {
            let mut message = message.clone();
            if message.mine {
                let known = saved
                    .statuses
                    .get(&message.message_id)
                    .copied()
                    .unwrap_or(SkipStatus::Accepted);
                message.status = Some(if replied { SkipStatus::Replied } else { known });
            } else {
                message.status = None;
                replied = true;
            }
            message
        })
        .collect();
    shown.reverse();
    shown
}

fn saved_you(saved: &Saved) -> Option<String> {
    saved.you.clone()
}

/// One page of `read_relay_conversation`: `{you, conversation_id,
/// messages (oldest first), earlier}`, `earlier` being the next `before`.
struct Page {
    you: Option<String>,
    messages: Vec<SkipMessage>,
    earlier: Option<String>,
}

impl Page {
    fn parse(value: &Value) -> Page {
        let messages: Vec<SkipMessage> = value["messages"]
            .as_array()
            .map(|items| items.iter().filter_map(message_of).collect())
            .unwrap_or_default();
        // `earlier` is the next `before`, or `true` when the tool only says
        // that more exist (then the oldest message here is the cursor).
        let earlier = match &value["earlier"] {
            Value::String(cursor) if !cursor.is_empty() => Some(cursor.clone()),
            Value::Number(cursor) => Some(cursor.to_string()),
            Value::Bool(true) => messages
                .iter()
                .min_by(|a, b| order(&a.message_id, &b.message_id))
                .map(|m| m.message_id.clone()),
            Value::Object(cursor) => cursor
                .get("before")
                .and_then(|b| b.as_str().map(str::to_string).or_else(|| b.as_u64().map(|n| n.to_string()))),
            _ => None,
        };
        let you = value["you"]
            .as_str()
            .map(str::trim)
            .filter(|you| !you.is_empty())
            .map(str::to_string);
        Page {
            you,
            messages,
            earlier,
        }
    }
}

fn message_of(value: &Value) -> Option<SkipMessage> {
    let id = value["message_id"]
        .as_str()
        .map(str::to_string)
        .or_else(|| value["message_id"].as_u64().map(|id| id.to_string()))?;
    Some(SkipMessage {
        message_id: id,
        mine: value["mine"].as_bool().unwrap_or(false),
        sender: value["sender"].as_str().unwrap_or_default().to_string(),
        text: value["text"].as_str().unwrap_or_default().to_string(),
        created_at: value["created_at"].as_str().unwrap_or_default().to_string(),
        thread_id: value["thread_id"].as_str().map(str::to_string),
        status: None,
    })
}

/// Relay message ids are decimal snowflakes: shorter is older.
fn order(a: &str, b: &str) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn valid_client_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The key every try of one message carries.
pub fn idempotency_key(client_id: &str) -> String {
    format!("desktop-skip-{client_id}")
}

fn load(path: &Path) -> Saved {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store(path: &Path, saved: &Saved) {
    if let Ok(bytes) = serde_json::to_vec(saved) {
        let _ = write_atomic(path, &bytes);
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

/// Deletes every saved conversation in `dir` but `keep`.
fn forget_others(dir: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && path.extension().is_some_and(|e| e == "json") {
            let _ = fs::remove_file(path);
        }
    }
}

/// Deletes every saved Skip conversation (sign-out).
pub fn forget(app_data_dir: &Path) {
    let _ = fs::remove_dir_all(app_data_dir.join(DIR));
}

/// The panel for `core`, as its account keeps it.
pub fn for_core(core: &Arc<Core>, account: Weak<crate::account::Account>) -> SkipPanel {
    let config = core.config();
    SkipPanel::new(
        &config.app_data_dir,
        config.env.get(ENVIRONMENT_KEY).cloned(),
        config.env.get(LEAD_ENVIRONMENT_KEY).cloned(),
        Arc::new(AccountHost(account)),
    )
}

/// Answers `method`, or `None` when this module has no such method.
pub async fn call(
    panel: &SkipPanel,
    method_name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    Some(match method_name {
        method::SkipPanelState::NAME => {
            answer::<method::SkipPanelState, _>(raw, |_: NoParams| async { Ok(panel.state()) }).await
        }
        method::SkipPanelRefresh::NAME => {
            answer::<method::SkipPanelRefresh, _>(raw, |_: NoParams| async {
                Ok(panel.refresh().await)
            })
            .await
        }
        method::SkipPanelEarlier::NAME => {
            answer::<method::SkipPanelEarlier, _>(raw, |_: NoParams| async {
                Ok(panel.earlier().await)
            })
            .await
        }
        method::SkipPanelSend::NAME => {
            answer::<method::SkipPanelSend, _>(raw, |p: SkipSendParams| async move {
                panel.send(&p.text, &p.client_id).await
            })
            .await
        }
        method::SkipPanelRetry::NAME => {
            answer::<method::SkipPanelRetry, _>(raw, |p: SkipOutgoingParams| async move {
                panel.retry(&p.client_id).await
            })
            .await
        }
        method::SkipPanelDiscard::NAME => {
            answer::<method::SkipPanelDiscard, _>(raw, |p: SkipOutgoingParams| async move {
                panel.discard(&p.client_id)
            })
            .await
        }
        method::SkipPanelSetEnabled::NAME => {
            answer::<method::SkipPanelSetEnabled, _>(raw, |p: SkipEnabledParams| async move {
                panel.set_enabled(p.enabled)
            })
            .await
        }
        _ => return None,
    })
}
