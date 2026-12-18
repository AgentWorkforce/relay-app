//! The identity snapshot Cloud last accepted. Supervision asks for a sync
//! every minute, and Cloud verifies every identity against Relaycast on each
//! one, so an unchanged snapshot is sent again only after `REFRESH`; a new
//! sign-in, changed account, or changed identity set is sent at once.

use super::{claude, payload::Payload, DesktopIdentitySync};
use agent_relay_node::relay::cloud_session::CloudAccount;
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::time::Instant;

const REFRESH: Duration = Duration::from_secs(30 * 60);
const RETRY_SKIPPED: Duration = Duration::from_secs(60);

pub(super) struct SyncedSnapshot {
    account: CloudAccount,
    generation: u64,
    payload: Payload,
    accepted_agents: BTreeSet<String>,
    /// These rows were explicitly refused for a stable ownership or shape
    /// reason. They remain unaccepted, but an unchanged PUT waits for REFRESH.
    deferred_agents: BTreeSet<String>,
    at: Instant,
    refresh_needed: bool,
}

impl DesktopIdentitySync {
    /// The exact current native identity must be in the accepted snapshot.
    /// A failed rename sync cannot reuse the previous sender's credential.
    pub(super) fn identity_synced(
        &self,
        account: &CloudAccount,
        generation: u64,
        source: &str,
        identity: &Value,
    ) -> bool {
        self.synced
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|snapshot| snapshot.accepted(account, generation, source, identity))
    }

    pub(super) fn identity_synced_in_payload(
        &self,
        account: &CloudAccount,
        generation: u64,
        current: &Payload,
        identity: &Value,
    ) -> bool {
        let Some(source) = current.body["source_id"].as_str() else {
            return false;
        };
        self.synced
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|snapshot| {
                snapshot.accepted(account, generation, source, identity)
                    && snapshot.payload.relay_workspace == current.relay_workspace
                    && snapshot.payload.body["attestation_key"] == current.body["attestation_key"]
                    && current.body["identities"]
                        .as_array()
                        .is_some_and(|identities| identities.contains(identity))
            })
    }

    pub(super) fn claude_sender_synced(
        &self,
        account: &CloudAccount,
        generation: u64,
        current: &Payload,
        sender: &claude::Sender,
    ) -> bool {
        self.synced
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|snapshot| {
                snapshot.account == *account
                    && snapshot.generation == generation
                    // A failed PUT schedules a refresh of the full snapshot.
                    // This exact sender keeps its acceptance until it expires.
                    && snapshot.at.elapsed() < REFRESH
                    && snapshot.payload.relay_workspace == current.relay_workspace
                    && snapshot.payload.body["source_id"] == current.body["source_id"]
                    && snapshot.payload.body["attestation_key"] == current.body["attestation_key"]
                    && snapshot.payload.claude_senders.contains(sender)
                    && snapshot.accepted_agents.contains(sender.agent_id())
            })
    }

    /// Whether Cloud has recently handled this exact snapshot. An unchanged
    /// transient skip retries soon; a stable refusal waits for refresh.
    pub(super) fn already_synced(
        &self,
        account: &CloudAccount,
        generation: u64,
        payload: &Payload,
    ) -> bool {
        self.synced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .is_some_and(|snapshot| {
                snapshot.account == *account
                    && snapshot.generation == generation
                    && snapshot.payload == *payload
                    && snapshot.fresh()
                    && (snapshot.at.elapsed() < RETRY_SKIPPED
                        || snapshot.payload.body["identities"]
                            .as_array()
                            .is_some_and(|rows| {
                                rows.iter().all(|row| {
                                    row["agent_id"].as_str().is_some_and(|id| {
                                        snapshot.accepted_agents.contains(id)
                                            || snapshot.deferred_agents.contains(id)
                                    })
                                })
                            }))
            })
    }

    pub(super) fn remember_synced(
        &self,
        account: CloudAccount,
        generation: u64,
        payload: Payload,
        response: &Value,
    ) {
        let (accepted_agents, deferred_agents) =
            accepted_agents(&payload.body, response).unwrap_or_default();
        *self
            .synced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(SyncedSnapshot {
            account,
            generation,
            payload,
            accepted_agents,
            deferred_agents,
            at: Instant::now(),
            refresh_needed: false,
        });
    }

    /// A failed refresh must be retried under the normal backoff, but it
    /// does not prove that Cloud removed an unchanged, accepted sender.
    pub(super) fn invalidate_sync_freshness(&self) {
        if let Some(snapshot) = self
            .synced
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            snapshot.refresh_needed = true;
        }
    }

    pub(super) fn forget_synced(&self) {
        *self
            .synced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

impl SyncedSnapshot {
    fn accepted(
        &self,
        account: &CloudAccount,
        generation: u64,
        source: &str,
        identity: &Value,
    ) -> bool {
        self.account == *account
            && self.generation == generation
            && self.at.elapsed() < REFRESH
            && self.payload.body["source_id"] == source
            && self.payload.body["identities"]
                .as_array()
                .is_some_and(|identities| identities.contains(identity))
            && identity["agent_id"]
                .as_str()
                .is_some_and(|id| self.accepted_agents.contains(id))
    }

    fn fresh(&self) -> bool {
        !self.refresh_needed && self.at.elapsed() < REFRESH
    }
}

/// Cloud's PUT can succeed while skipping some or all agents. A versioned
/// snapshot requires a receipt confirming both the version and accepted count.
fn accepted_agents(body: &Value, response: &Value) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let version = body.get("claude_attestation_version");
    if version.is_some_and(|version| response.get("claude_attestation_version") != Some(version)) {
        return None;
    }
    let rows = body["identities"].as_array()?;
    let mut accepted = BTreeSet::new();
    let mut deferred = BTreeSet::new();
    for row in rows {
        if !accepted.insert(row["agent_id"].as_str()?.to_owned()) {
            return None;
        }
    }
    if let Some(skipped) = response.get("skipped") {
        for row in skipped.as_array()? {
            let id = row["agent_id"].as_str()?;
            if !accepted.remove(id) {
                return None;
            }
            if matches!(
                row["reason"].as_str()?,
                "not_owned" | "invalid_codex_sender"
            ) {
                deferred.insert(id.to_owned());
            }
        }
    }
    if response["synced"].as_u64()? != accepted.len() as u64 {
        return None;
    }
    Some((accepted, deferred))
}
