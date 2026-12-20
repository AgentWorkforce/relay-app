//! The route Agent Relay's Claude Code PreToolUse hook asks
//! (`claude-attestation-hook`, [`crate::claude_attestation`]):
//!
//! ```text
//! POST /claude/attestation   {"session_id", "tool_name", "tool_use_id"}
//! → {"attestation": "<compact JWS>", "native_join", "handoff"}
//! ```
//!
//! A proof is signed only for a hosted Agent Relay tool called from the
//! Claude Code chat the caller runs inside, when that chat is registered
//! here and Cloud verifies Claude proofs for the signed-in account. When
//! Cloud takes proofs ahead of the call (`claude_attestation_handoff`), the
//! proof is handed to Cloud before this answers, and `handoff` tells the hook
//! to leave the call unchanged. A failed handoff is an error, never a
//! fallback to the arguments: Claude's auto mode refuses a rewritten call.
//!
//! When Cloud also waits for a proof that arrives after its call
//! (`claude_attestation_async_handoff`, declared by this login in
//! [`crate::desktop_identity::async_handoff`]), the route answers at once
//! with `pending` and hands the proof off in the background. A slow Cloud
//! then delays the call instead of failing the hook. A call from this chat
//! that the route refuses before answering gets a marker instead, so Cloud
//! stops waiting for it. A call answered `pending` never gets one: if its
//! proof cannot be made or Cloud refuses it, Cloud's wait ends the call
//! (the owner's decision, 2026-11-28).
//! `join_relay` keeps the synchronous handoff: it is denied without a proof.
//! A background attempt is dropped once the account or its generation changes.

use crate::claude_attestation::{self as attestation, Claims};
use crate::desktop_identity::{async_handoff::handoff_path, claude::ClaudeIdentity, Identities};
use agent_relay_node::relay::cloud_session::{CloudAccount, CloudError};
use agent_relay_node::relay::outbound::{payload, Outbound, OutboundError, Purpose, Request};
use agent_relay_node::relay::store::{SessionKind, Target};
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn field<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    fields.get(name).and_then(Value::as_str)
}

fn invalid(message: &str) -> OutboundError {
    OutboundError::new(400, "invalid_request", message)
}

fn unavailable(message: &str) -> OutboundError {
    OutboundError::new(409, "attestation_unavailable", message)
}

/// The handoff waits at most this long, within the hook's own timeout.
const HANDOFF_TIMEOUT: Duration = Duration::from_secs(3);
const HANDOFF_RESERVE: Duration = Duration::from_secs(1);
const ROUTE_BUDGET: Duration = Duration::from_millis(3_750);
/// A background handoff (proof or marker) keeps retrying for this long:
/// less than the 10 seconds Cloud waits for it.
const BACKGROUND_BUDGET: Duration = Duration::from_secs(9);
/// One background request waits at most this long before it is retried.
const BACKGROUND_ATTEMPT: Duration = Duration::from_secs(5);
/// The pause before a background request is retried.
const BACKGROUND_RETRY: Duration = Duration::from_millis(250);

fn identity_stale() -> OutboundError {
    OutboundError::new(
        409,
        "claude_identity_stale",
        "Agent Relay could not confirm this chat's current desktop identity. Wait a moment and retry.",
    )
}

fn missing_claude_identity(spawned: bool) -> OutboundError {
    if !spawned {
        return identity_stale();
    }
    OutboundError::new(
        409,
        "handoff_refused",
        "Agent Relay has no verified launch binding for this spawned Claude chat. Check the launch status and Desktop sync.",
    )
}

pub(crate) async fn refresh_worker_before(
    identities: &Identities,
    target: &Target,
    deadline: Instant,
) -> Result<(), OutboundError> {
    let wait = deadline
        .checked_duration_since(Instant::now())
        .ok_or_else(identity_stale)?;
    tokio::time::timeout(wait, identities.refresh_worker_receipt(target))
        .await
        .map_err(|_| identity_stale())?
        .map_err(|error| handoff_refused(&error).unwrap_or_else(identity_stale))
}

fn handoff_failed() -> OutboundError {
    OutboundError::new(
        503,
        "handoff_failed",
        "Agent Relay could not hand this chat's proof to the hosted service. Retry the call.",
    )
}

/// Why Cloud took no proof, when trying the next call the same way would
/// fail the same way: a 409 `handoff_refused` whose message (one of a fixed
/// set, never Cloud's own text) says what to do instead. Everything else
/// (unreachable, too slow, a 5xx, a 429, or a 409 for a tool call id already
/// handed off) stays a retryable [`handoff_failed`].
fn handoff_refused(error: &CloudError) -> Option<OutboundError> {
    let message = match error {
        CloudError::SignedOut => "Agent Relay is signed out, so the hosted service cannot take this chat's proof. Sign in to Agent Relay, then retry.",
        CloudError::Rejected | CloudError::Status { status: 401, .. } => "The hosted service no longer accepts Agent Relay's sign-in. Sign in to Agent Relay again, then retry.",
        CloudError::GateOnly { .. } => "This workspace is gate-only, so hosted Agent Relay tools are not available to this chat.",
        CloudError::Status { status: 400, .. } => "The hosted service refused this chat's proof as unusable (HTTP 400). Sign out of Agent Relay and sign in again, then retry. Retrying without that will not help.",
        CloudError::Status { status: 403, .. } => "The hosted service does not accept this computer's chat key (HTTP 403). Keep Agent Relay open for about a minute so it syncs the key again, then retry. If it keeps happening, sign out of Agent Relay and sign in again.",
        CloudError::Status { status: 404, .. } => "The hosted service does not take Claude chat proofs for this workspace (HTTP 404). Check that Agent Relay is signed in to the workspace this chat uses.",
        CloudError::Status { .. } | CloudError::Unreachable | CloudError::AccessBlocked(_) => {
            return None
        }
    };
    Some(OutboundError::new(409, "handoff_refused", message))
}

/// What the diagnostics log records for a failed handoff: the status Cloud
/// answered, never its body or the proof.
pub(crate) fn handoff_failure(error: &CloudError) -> String {
    match error {
        CloudError::SignedOut => "failed: signed out".into(),
        CloudError::Rejected => "failed: sign-in rejected".into(),
        CloudError::Status { status, .. } => format!("failed: HTTP {status}"),
        CloudError::Unreachable => "failed: Cloud unreachable".into(),
        CloudError::AccessBlocked(_) => "failed: blocked by Cloudflare Access".into(),
        CloudError::GateOnly { .. } => "failed: gate-only workspace".into(),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn requested_name(
    fields: &Map<String, Value>,
    tool: &str,
) -> Result<Option<String>, OutboundError> {
    if tool != "join_relay" {
        return Ok(None);
    }
    fields
        .get("registration")
        .map(|requested| {
            requested
                .as_object()
                .and_then(|fields| fields.get("name"))
                .and_then(Value::as_str)
                .and_then(agent_relay_node::relay::agents::normalize_name)
                .ok_or_else(|| {
                    OutboundError::new(
                        400,
                        "invalid_name",
                        "Use 2–48 lowercase letters, digits and single dashes.",
                    )
                })
        })
        .transpose()
}

fn require_matching_name(mismatch: bool, allowed: bool) -> Result<(), OutboundError> {
    if !mismatch {
        return Ok(());
    }
    if !allowed {
        return Err(OutboundError::new(
            403,
            "not_allowed",
            "Turn on Let sessions put themselves on the relay in Agent Relay Settings first.",
        ));
    }
    Err(OutboundError::new(409, "registration_required", "Register this local chat under the requested name through the normal command permission check, then retry the join."))
}

struct Binding {
    identities: Identities,
    account: CloudAccount,
    generation: u64,
    target: Target,
    identity: ClaudeIdentity,
    handoff: bool,
}

impl Binding {
    fn current(&self) -> bool {
        self.handoff == self.identities.claude_attestation_handoff()
            && self.identities.claude_identity_accepted(
                &self.account,
                self.generation,
                &self.target,
                &self.identity,
            )
    }

    async fn proof(
        &self,
        key: &attestation::Key,
        tool: &str,
        tool_use_id: &str,
        deadline: Instant,
    ) -> Result<String, OutboundError> {
        let sync_deadline = if self.handoff {
            deadline - HANDOFF_RESERVE
        } else {
            deadline
        };
        if !self
            .identities
            .sync_claude_identity(
                &self.account,
                self.generation,
                &self.target,
                &self.identity,
                sync_deadline,
            )
            .await
            || !self.identity.key_matches(&key.registration())
            || !self.current()
            || Instant::now() >= deadline
        {
            return Err(identity_stale());
        }
        let claims = Claims::new(
            &self.target.id,
            self.identity.source(),
            tool_use_id,
            tool,
            now_secs(),
        );
        let sender = self.identity.sender();
        if sender.binds_credential {
            key.sign_for_sender(
                claims,
                attestation::ProofSender {
                    agent_id: sender.agent_id(),
                    token: sender.token(),
                    link_address: &sender.link_address,
                    workspace_id: &self.account.workspace_id,
                    user_id: self.account.user_id.as_deref().ok_or_else(identity_stale)?,
                },
            )
        } else {
            key.sign(&claims)
        }
        .ok_or_else(|| unavailable("The proof could not be signed."))
    }

    async fn dispatch(
        &self,
        tool: &str,
        proof: &str,
        deadline: Instant,
    ) -> Result<(), OutboundError> {
        if Instant::now() >= deadline || !self.current() {
            return Err(identity_stale());
        }
        if !self.handoff {
            return Ok(());
        }
        let budget = deadline
            .saturating_duration_since(Instant::now())
            .min(HANDOFF_TIMEOUT);
        let sent = tokio::time::timeout(
            budget,
            self.identities.plugins.cloud.request(
                "POST",
                handoff_path(&self.account),
                Some(json!({ "attestation": proof })),
            ),
        )
        .await;
        let (failure, refusal) = match sent {
            Ok(Ok(_)) => return self.current().then_some(()).ok_or_else(identity_stale),
            Ok(Err(error)) => (handoff_failure(&error), handoff_refused(&error)),
            Err(_) => (format!("timed out after {} ms", budget.as_millis()), None),
        };
        agent_relay_node::relay::diagnostics::write(format_args!(
            "Claude proof handoff for {tool} {failure}"
        ));
        Err(refusal.unwrap_or_else(handoff_failed))
    }

    /// What a proof needs that no identity sync can supply, checked before
    /// the hook is answered `pending`: this key is the one the identity
    /// registered, and a proof bound to the chat's credential has a user.
    fn signable(&self, key: &attestation::Key) -> bool {
        self.identity.key_matches(&key.registration())
            && (!self.identity.sender().binds_credential || self.account.user_id.is_some())
    }

    /// Answers the hook `pending` and hands off in the background, or gives
    /// the identities back when this key cannot sign the chat's proof.
    fn answer_pending(
        self,
        key: Arc<attestation::Key>,
        tool: &str,
        tool_use_id: &str,
        native_join: bool,
    ) -> Result<Value, Identities> {
        if !self.signable(&key) {
            return Err(self.identities);
        }
        tokio::spawn(self.hand_off_in_background(key, tool.into(), tool_use_id.into()));
        Ok(json!({
            "attestation": null, "native_join": native_join, "handoff": true, "pending": true,
        }))
    }

    /// The async handoff, after the hook was answered: the proof once it is
    /// signed (syncing this chat's identity first if Cloud lacks it), and
    /// nothing when it cannot be. Every outcome is one diagnostics line
    /// naming the tool, never the proof or the tool call id.
    async fn hand_off_in_background(
        self,
        key: Arc<attestation::Key>,
        tool: String,
        tool_use_id: String,
    ) {
        let started = Instant::now();
        let deadline = started + BACKGROUND_BUDGET;
        // The call already left needing this chat's identity. Whether its
        // proof cannot be made or Cloud refuses it, no marker follows, so
        // Cloud's wait ends the call and it never runs without that identity
        // (the owner's decision, 2026-11-28).
        let outcome = match self.proof(&key, &tool, &tool_use_id, deadline).await {
            Ok(proof) => match self.deposit(json!({ "attestation": proof }), deadline).await {
                Ok(()) => "handed off".to_string(),
                Err(failure) => failure,
            },
            Err(_) => "could not sign".to_string(),
        };
        agent_relay_node::relay::diagnostics::write(format_args!(
            "Claude proof background handoff for {tool} {outcome} after {} ms",
            started.elapsed().as_millis()
        ));
    }

    async fn deposit(&self, body: Value, deadline: Instant) -> Result<(), String> {
        deposit(&self.identities, &self.account, self.generation, body, deadline).await
    }
}

/// POSTs one handoff body until Cloud answers, a refusal, or `deadline`.
/// Returns why it gave up, if it did: `dropped`, `refused: …`, `failed: …`
/// or `timed out`, with the status Cloud last answered and never its body.
/// Each attempt is for the account generation the call was made in: after a
/// sign-out, an account switch or a new generation, the body is dropped
/// instead of sent.
async fn deposit(
    identities: &Identities,
    account: &CloudAccount,
    generation: u64,
    body: Value,
    deadline: Instant,
) -> Result<(), String> {
    let mut failure = "timed out".to_string();
    while Instant::now() < deadline {
        let cloud = &identities.plugins.cloud;
        if cloud.account().as_ref() != Some(account) || cloud.identity_sync_generation() != generation
        {
            return Err("dropped".into());
        }
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(BACKGROUND_ATTEMPT);
        let sent = tokio::time::timeout(
            wait,
            identities
                .plugins
                .cloud
                .request("POST", handoff_path(account), Some(body.clone())),
        )
        .await;
        match sent {
            Ok(Ok(_)) => return Ok(()),
            // A refusal comes again: the proof, or a marker, is not wanted.
            Ok(Err(error @ CloudError::Status { status, .. }))
                if !matches!(status, 408 | 429 | 500..=599) =>
            {
                return Err(handoff_failure(&error).replacen("failed", "refused", 1));
            }
            Ok(Err(
                error @ (CloudError::Rejected | CloudError::SignedOut | CloudError::GateOnly { .. }),
            )) => {
                return Err(handoff_failure(&error).replacen("failed", "refused", 1));
            }
            Ok(Err(error)) => failure = handoff_failure(&error),
            Err(_) => failure = "timed out".into(),
        }
        tokio::time::sleep(
            BACKGROUND_RETRY.min(deadline.saturating_duration_since(Instant::now())),
        )
        .await;
    }
    Err(failure)
}

/// In the background, tells Cloud that no proof is coming for this call.
fn spawn_marker(
    identities: Identities,
    account: CloudAccount,
    generation: u64,
    tool_use_id: String,
) {
    tokio::spawn(async move {
        let deadline = Instant::now() + BACKGROUND_BUDGET;
        let body = json!({ "unattested": tool_use_id });
        if let Err(failure) = deposit(&identities, &account, generation, body, deadline).await {
            agent_relay_node::relay::diagnostics::write(format_args!(
                "Claude proof marker {failure}"
            ));
        }
    });
}

/// Signs a proof for the hook in chat `pid`, for a tool on `server`: the
/// hosted entry this build installed.
pub(crate) async fn route(
    outbound: &Outbound,
    key: Option<Arc<attestation::Key>>,
    server: String,
    pid: i32,
    uid: u32,
    request: &Request,
) -> Result<Value, OutboundError> {
    let deadline = Instant::now() + ROUTE_BUDGET;
    let fields = payload(request, Purpose::Json)?;
    let session_id = field(&fields, "session_id")
        .map(str::to_ascii_lowercase)
        .filter(|id| agent_relay_node::relay::store::is_uuid(id))
        .ok_or_else(|| invalid("session_id must be a Claude Code session id."))?;
    let tool = field(&fields, "tool_name")
        .and_then(|name| attestation::tool_on(name, &server))
        .ok_or_else(|| invalid("tool_name must name a hosted Agent Relay tool."))?;
    let tool_use_id = field(&fields, "tool_use_id")
        .filter(|id| attestation::valid_tool_use_id(id))
        .ok_or_else(|| invalid("tool_use_id must be Claude's tool call id."))?;
    let identities = Identities::new(outbound.core.clone());
    let cloud = &outbound.core.plugins.cloud;
    let account = cloud
        .account()
        .ok_or_else(|| unavailable("Sign in to Agent Relay before joining this chat."))?;
    let generation = cloud.identity_sync_generation();
    if !identities.claude_attestation_verified() {
        return Err(unavailable(
            "The hosted service does not verify Claude chat identity yet.",
        ));
    }
    // The kernel names the chat the hook runs in; the hook's own
    // session_id must be that chat, so no other process can borrow it.
    let target = Target::new(SessionKind::ClaudeTerminal, session_id);
    let caller = outbound.identify(pid, uid).await?;
    if caller.target.kind != target.kind || !caller.target.id.eq_ignore_ascii_case(&target.id) {
        return Err(OutboundError::not_a_session());
    }
    // From here the caller is this chat. While Cloud may wait on this
    // login's calls, a call of this chat that gets no proof gets a marker.
    let markers = identities.claude_markers_expected();
    let marked = |error: OutboundError, identities: Identities| {
        if markers {
            spawn_marker(identities, account.clone(), generation, tool_use_id.to_string());
        }
        error
    };
    let refresh = refresh_worker_before(&identities, &target, deadline).await;
    let prepared = refresh.and_then(|()| {
        let requested_name = requested_name(&fields, tool)?;
        let spawned = check_registration(outbound, &target, requested_name.as_deref())?;
        let identity = identities
            .current_claude_identity(&account, generation, &target)
            .ok_or_else(|| missing_claude_identity(spawned))?;
        let native_join = check_join(&identity, &fields, tool, requested_name.as_deref())?;
        let key = key.ok_or_else(|| unavailable("The attestation key is unavailable."))?;
        Ok((identity, native_join, key))
    });
    let (identity, native_join, key) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => return Err(marked(error, identities)),
    };
    let handoff = identities.claude_attestation_handoff();
    // A join stays synchronous: it registers this chat's identity at Cloud,
    // so it never goes out before its proof is in, and a proof that fails
    // denies it rather than letting it run without the chat's identity.
    let background = handoff && tool != "join_relay" && identities.claude_async_handoff();
    let binding = Binding {
        identities,
        account: account.clone(),
        generation,
        target,
        identity,
        handoff,
    };
    if background {
        return binding
            .answer_pending(key, tool, tool_use_id, native_join)
            .map_err(|identities| marked(identity_stale(), identities));
    }
    let signed = match binding.proof(&key, tool, tool_use_id, deadline).await {
        Ok(proof) => binding.dispatch(tool, &proof, deadline).await.map(|()| proof),
        Err(error) => Err(error),
    };
    match signed {
        Ok(proof) => {
            Ok(json!({ "attestation": proof, "native_join": native_join, "handoff": handoff }))
        }
        Err(error) => Err(marked(error, binding.identities)),
    }
}

fn check_registration(
    outbound: &Outbound,
    target: &Target,
    requested_name: Option<&str>,
) -> Result<bool, OutboundError> {
    let registration = outbound.core.store.read(|store| {
        store
            .registration_for(target)
            .filter(|registration| registration.missing_since.is_none())
            .cloned()
    });
    let mismatch = requested_name.is_some_and(|name| {
        registration
            .as_ref()
            .is_none_or(|registration| registration.display_name() != name)
    });
    require_matching_name(mismatch, outbound.core.allows_self_registration())?;
    let registration = registration.ok_or_else(OutboundError::not_registered)?;
    Ok(registration.spawn.is_some())
}

fn check_join(
    identity: &ClaudeIdentity,
    fields: &Map<String, Value>,
    tool: &str,
    requested_name: Option<&str>,
) -> Result<bool, OutboundError> {
    if tool != "join_relay" {
        return Ok(false);
    }
    let sender = identity.sender();
    if requested_name.is_some_and(|name| name != sender.display_name) {
        return Err(identity_stale());
    }
    if let Some(address) = fields.get("desktop_address") {
        if !address.as_str().is_some_and(|address| {
            address.trim() == sender.link_address || address.trim() == sender.address()
        }) {
            return Err(invalid("Use this chat's Agent Relay address."));
        }
    }
    Ok(requested_name.is_some())
}

#[cfg(test)]
pub(crate) mod tests;
