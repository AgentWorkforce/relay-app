//! Build the wire snapshot and keep the provenance used by Claude proofs.
use super::{claude, native, owner_matches, verified_as_account_workspace, Identities};
use agent_relay_node::relay::{
    cloud_session::CloudAccount,
    state::{SpawnClaimState, SpawnState, Verification},
    store::{Registration, Target},
    workspace::Secret,
};
use serde_json::{json, Value};

#[derive(PartialEq)]
pub(super) struct Payload {
    pub(super) body: Value,
    pub(super) claude_senders: Vec<claude::Sender>,
    pub(super) relay_workspace: RelayWorkspace,
}

#[derive(PartialEq)]
pub(super) struct RelayWorkspace {
    base_url: String,
    id: Option<String>,
    key: Secret,
}

/// A scoped row names the original spawn's own native chat and credential.
/// Its invocation and node identify the binding Cloud must reverify.
fn spawned_identity(
    registration: &Registration,
    token: &Secret,
    prefix: &str,
    support: native::Support,
) -> Option<Value> {
    let spawn = registration.spawn.as_ref()?;
    if registration.archived_at.is_some()
        || spawn.taken_over_at.is_some()
        || spawn.node_id.is_empty()
        || spawn.invocation_id.is_empty()
        || token.expose().is_empty()
    {
        return None;
    }
    let mut identity = native::row(registration, token, prefix);
    native::attach(&mut identity, &registration.target, support);
    identity.get("native_session")?;
    identity["spawn_origin"] = json!({
        "node_id": spawn.node_id,
        "invocation_id": spawn.invocation_id,
    });
    Some(identity)
}

impl Identities {
    /// The complete identity set this desktop syncs for the account, or
    /// `None` when there is nothing it may send now.
    pub(super) fn sync_payload(
        &self,
        account: &CloudAccount,
        generation: u64,
        target: Option<&Target>,
    ) -> Option<Payload> {
        // Agent tokens go only with a session confirmed as this person's.
        let (support, attestation_key) = self.native_support(account, generation);
        let active_workspace = self.workspace();
        let status = self.status();
        let active_status = status.workspace;
        let claimed_spawn_node = status
            .spawn
            .filter(|spawn| {
                support.spawned_actor
                    && spawn.state == SpawnState::Live
                    && spawn
                        .claim
                        .as_ref()
                        .is_some_and(|claim| claim.state == SpawnClaimState::Claimed)
            })
            .and_then(|spawn| spawn.node_name);
        self.store.read(|store| {
            let source_id = store.desktop_sync_source_id.clone()?;
            let cloud = store.cloud.as_ref()?;
            if cloud.account_workspace_id.as_deref() != Some(account.workspace_id.as_str()) {
                return None;
            }
            // Relaycast can issue multiple keys for one workspace. Accept an
            // active local key only after Relaycast verified its workspace
            // id against the account binding; key equality remains the safe
            // path before verification completes.
            let active_is_account_workspace = verified_as_account_workspace(
                active_workspace.as_ref(),
                &active_status,
                cloud.workspace_id.as_ref(),
            );
            let unresolved_active_key = active_workspace.as_ref().is_some_and(|workspace| {
                workspace.base_url == cloud.base_url
                    && workspace.key != cloud.key
                    && matches!(
                        active_status.verification,
                        Verification::Pending | Verification::Unreachable
                    )
                    && store.registrations.iter().any(|registration| {
                        store.tokens.contains_key(&registration.name)
                            && registration.base_url == workspace.base_url
                            && registration
                                .workspace_key
                                .as_ref()
                                .is_none_or(|key| key == &workspace.key)
                    })
            });
            // Do not briefly delete a valid alternate-key set while its
            // workspace lookup is still pending or retryable. A rejected
            // key is resolved (and therefore safely excluded).
            if unresolved_active_key {
                return None;
            }
            // An absent registration's token stays on this computer: Cloud
            // acts as the identities it holds, and an ended session's agent
            // must not look present anywhere until the session runs again.
            let mut claude_senders = Vec::new();
            let identities: Vec<Value> = store
                .registrations
                .iter()
                .filter(|registration| registration.missing_since.is_none())
                .filter(|registration| target.is_none_or(|target| registration.target == *target))
                // A token on this computer is not permission to transfer the
                // agent when a different person signs in: an agent recorded
                // for someone else (or another workspace) stays here. Cloud
                // also verifies each agent's ownership.
                .filter(|registration| {
                    store
                        .agent_owners
                        .get(&registration.agent_id)
                        .is_none_or(|owner| owner_matches(owner, account))
                })
                .filter_map(|registration| {
                    let token = store.tokens.get(&registration.name)?;
                    let key = registration.workspace_key.as_ref().or_else(|| {
                        active_workspace
                            .as_ref()
                            .filter(|workspace| workspace.base_url == registration.base_url)
                            .map(|workspace| &workspace.key)
                    });
                    let key_matches = key == Some(&cloud.key)
                        || (active_is_account_workspace
                            && key == active_workspace.as_ref().map(|workspace| &workspace.key));
                    if registration.base_url != cloud.base_url || !key_matches {
                        return None;
                    }
                    if let Some(spawn) = &registration.spawn {
                        // Relay credits this exact agent only after verifying
                        // its node claim. A legacy unowned row or a claim for
                        // another workspace cannot supply this provenance.
                        let owner = store.agent_owners.get(&registration.agent_id)?;
                        if claimed_spawn_node.as_deref() != Some(spawn.node_name.as_str())
                            || owner.workspace_id.as_deref() != Some(account.workspace_id.as_str())
                            || spawn.owner.as_ref().is_some_and(|bound| {
                                bound.user_id != owner.user_id
                                    || bound.workspace_id != account.workspace_id
                                    || cloud.workspace_id.as_deref()
                                        != Some(bound.relay_workspace_id.as_str())
                            })
                            || spawn.gate_launch
                        {
                            return None;
                        }
                        return spawned_identity(
                            registration,
                            token,
                            &self.machine_prefix,
                            support,
                        )
                        .map(|identity| vec![identity]);
                    }
                    let rows =
                        native::identities(registration, token, &self.machine_prefix, support);
                    if let Some(sender) = claude::Sender::from_rows(
                        registration,
                        &self.machine_prefix,
                        support,
                        &rows,
                    ) {
                        claude_senders.push(sender);
                    }
                    Some(rows)
                })
                .flatten()
                .collect();
            let mut body = json!({"source_id": source_id, "identities": identities});
            if support.claude_active_alias {
                body["claude_attestation_version"] =
                    json!(crate::claude_attestation::BOUND_PROOF_VERSION);
            }
            Some(Payload {
                body: native::with_attestation_key(body, attestation_key.as_ref()),
                claude_senders,
                relay_workspace: RelayWorkspace {
                    base_url: cloud.base_url.clone(),
                    id: cloud.workspace_id.clone(),
                    key: cloud.key.clone(),
                },
            })
        })
    }
}
