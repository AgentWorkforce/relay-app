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
    receipt: Option<Receipt>,
    at: Instant,
    refresh_needed: bool,
}

impl DesktopIdentitySync {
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
                    && snapshot.payload.body.get("claude_attestation_version")
                        == current.body.get("claude_attestation_version")
                    && snapshot.receipt.as_ref().is_some_and(|receipt| {
                        receipt.accepted_agents.contains(sender.agent_id())
                            || (!sender.binds_credential
                                && receipt.legacy_claude_agents.contains(sender.agent_id()))
                    })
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
                    && (snapshot.at.elapsed() < RETRY_SKIPPED || snapshot.accounted_for(true))
            })
    }

    pub(super) fn remember_synced(
        &self,
        account: CloudAccount,
        generation: u64,
        payload: Payload,
        response: &Value,
    ) -> bool {
        let receipt = parse_receipt(&payload.body, response).map(|mut receipt| {
            receipt.legacy_claude_agents.retain(|id| {
                payload
                    .claude_senders
                    .iter()
                    .any(|sender| !sender.binds_credential && sender.agent_id() == id)
            });
            receipt
        });
        let snapshot = SyncedSnapshot {
            account,
            generation,
            payload,
            receipt,
            at: Instant::now(),
            refresh_needed: false,
        };
        let complete = snapshot.accounted_for(false);
        *self
            .synced
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(snapshot);
        complete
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
            && identity["agent_id"].as_str().is_some_and(|id| {
                self.receipt
                    .as_ref()
                    .is_some_and(|receipt| receipt.accepted_agents.contains(id))
            })
    }

    fn accounted_for(&self, include_deferred: bool) -> bool {
        self.receipt.as_ref().is_some_and(|receipt| {
            self.payload.body["identities"]
                .as_array()
                .is_some_and(|rows| {
                    let deferred = if include_deferred {
                        receipt.deferred_agents.len()
                    } else {
                        0
                    };
                    rows.len()
                        == receipt.accepted_agents.len()
                            + receipt.legacy_claude_agents.len()
                            + deferred
                })
        })
    }

    fn fresh(&self) -> bool {
        !self.refresh_needed && self.at.elapsed() < REFRESH
    }
}

#[derive(Default)]
struct Receipt {
    accepted_agents: BTreeSet<String>,
    legacy_claude_agents: BTreeSet<String>,
    // Stable ownership and shape refusals remain unaccepted, but an unchanged
    // snapshot waits until REFRESH before sending these rows again.
    deferred_agents: BTreeSet<String>,
}

/// A successful PUT can skip identities. All submitted agents must be
/// accounted for, with a narrow exception for unversioned Claude V1 senders.
fn parse_receipt(body: &Value, response: &Value) -> Option<Receipt> {
    response.as_object()?;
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
                row["reason"].as_str().unwrap_or_default(),
                "not_owned" | "invalid_codex_sender"
            ) {
                deferred.insert(id.to_owned());
            }
        }
    }
    let mut receipt = Receipt {
        deferred_agents: deferred,
        ..Receipt::default()
    };
    match response.get("synced") {
        Some(count)
            if count.as_u64() == Some(accepted.len() as u64)
                && explicit_acceptance_matches(response, &accepted) =>
        {
            receipt.accepted_agents = accepted;
        }
        None | Some(Value::Bool(true))
            if version.is_none()
                && !rows.is_empty()
                && response.get("accepted_agents").is_none() =>
        {
            receipt.legacy_claude_agents = rows
                .iter()
                .filter(|row| row["native_session"]["kind"] == "claude")
                .filter_map(|row| row["agent_id"].as_str())
                .filter(|id| accepted.contains(*id))
                .map(str::to_owned)
                .collect();
        }
        _ => return None,
    }
    Some(receipt)
}

/// Cloud can include the committed IDs explicitly. The numeric/skip receipt
/// used by older servers is sufficient when this field is absent.
fn explicit_acceptance_matches(response: &Value, accepted: &BTreeSet<String>) -> bool {
    let Some(ids) = response.get("accepted_agents") else {
        return true;
    };
    let Some(ids) = ids.as_array() else {
        return false;
    };
    ids.len() == accepted.len()
        && ids
            .iter()
            .map(Value::as_str)
            .collect::<Option<BTreeSet<_>>>()
            .is_some_and(|supplied| supplied.into_iter().eq(accepted.iter().map(String::as_str)))
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_receipts_only_cover_unskipped_claude_rows() {
        let mut body = json!({"identities": [
            {"agent_id":"a","native_session":{"kind":"claude"}},
            {"agent_id":"b","native_session":{"kind":"codex"}},
            {"agent_id":"c","native_session":{"kind":"copilot"}}
        ]});
        for response in [json!({}), json!({"synced":true})] {
            let receipt = parse_receipt(&body, &response).unwrap();
            assert!(receipt.accepted_agents.is_empty());
            assert_eq!(receipt.legacy_claude_agents, BTreeSet::from(["a".into()]));
        }
        let skipped = json!({"skipped":[{"agent_id":"a"}]});
        assert!(parse_receipt(&body, &skipped)
            .unwrap()
            .legacy_claude_agents
            .is_empty());
        for invalid in [
            json!(null),
            json!({"synced":false}),
            json!({"synced":1}),
            json!({"skipped":null}),
        ] {
            assert!(parse_receipt(&body, &invalid).is_none());
        }
        body["claude_attestation_version"] = json!(2);
        assert!(parse_receipt(
            &body,
            &json!({"claude_attestation_version":2,"synced":true})
        )
        .is_none());
    }
    #[test]
    fn receipts_account_for_each_submitted_agent() {
        let body = json!({"identities":[{"agent_id":"original"},{"agent_id":"sender"}]});
        let partial = parse_receipt(
            &body,
            &json!({
                "synced":1, "accepted_agents":["original"],
                "skipped":[{"agent_id":"sender","reason":"invalid_codex_sender"}]
            }),
        )
        .unwrap();
        assert_eq!(partial.accepted_agents, BTreeSet::from(["original".into()]));
        assert_eq!(partial.deferred_agents, BTreeSet::from(["sender".into()]));
        for invalid in [
            json!({"synced":1,"accepted_agents":["sender"],"skipped":[{"agent_id":"sender"}]}),
            json!({"synced":2,"accepted_agents":["original","original"]}),
            json!({"synced":2,"accepted_agents":null}),
            json!({"synced":true,"accepted_agents":["original","sender"]}),
            json!({"synced":"2"}),
            json!({"synced":1}),
            json!({"synced":1,"skipped":[{"agent_id":"unknown"}]}),
            json!({"synced":0,"skipped":[{"agent_id":"sender"},{"agent_id":"sender"}]}),
            json!({"synced":2,"skipped":null}),
        ] {
            assert!(parse_receipt(&body, &invalid).is_none(), "{invalid}");
        }
        let empty = json!({"identities":[]});
        assert!(parse_receipt(&empty, &json!({"synced":true})).is_none());
        assert!(parse_receipt(&empty, &json!({"synced":0})).is_some());
    }
}
