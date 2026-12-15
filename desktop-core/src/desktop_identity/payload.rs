//! Build the wire snapshot and keep the provenance used by Claude proofs.
use super::{claude, native, owner_matches, verified_as_account_workspace, Identities};
use agent_relay_node::relay::{
    cloud_session::CloudAccount,
    spawn::node::NODE_FILE,
    state::{SpawnClaimState, SpawnState, SpawnStatus, Verification},
    store::Target,
    workspace::Secret,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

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

/// The enrollment record for the node the pinned core reports as live.
/// Read only the metadata needed to identify its workspace and immutable ID.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpawnNodeEnrollment {
    #[serde(rename = "nodeID")]
    node_id: String,
    node_name: String,
    #[serde(rename = "baseURL")]
    base_url: String,
    workspace: String,
}

impl SpawnNodeEnrollment {
    fn live_claimed(status: &SpawnStatus, app_data_dir: &Path) -> Option<Self> {
        if status.state != SpawnState::Live
            || status.claim.as_ref()?.state != SpawnClaimState::Claimed
        {
            return None;
        }
        let bytes = std::fs::read(app_data_dir.join(NODE_FILE)).ok()?;
        let enrollment: Self = serde_json::from_slice(&bytes).ok()?;
        // The status only exposes the current enrollment's name. Once
        // paired with that enrollment, compare spawns by node ID.
        (status.node_name.as_deref() == Some(enrollment.node_name.as_str())).then_some(enrollment)
    }

    fn matches_workspace(&self, base_url: &str, key: &Secret) -> bool {
        let digest = format!("{:x}", Sha256::digest(key.expose().as_bytes()));
        self.base_url == base_url && self.workspace == digest[..16]
    }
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
            .filter(|_| support.spawned_native_session && target.is_none())
            .and_then(|spawn| SpawnNodeEnrollment::live_claimed(&spawn, &self.config.app_data_dir));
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
            let claimed_spawn_node_id = claimed_spawn_node.as_ref().and_then(|node| {
                let key = match &active_workspace {
                    Some(workspace)
                        if workspace.base_url == cloud.base_url
                            && (workspace.key == cloud.key || active_is_account_workspace) =>
                    {
                        &workspace.key
                    }
                    Some(_) => return None,
                    None => &cloud.key,
                };
                node.matches_workspace(&cloud.base_url, key)
                    .then_some(node.node_id.as_str())
            });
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
                        // Core-created spawns have no SpawnOwner: Relaycast's
                        // invoke does not identify a person. Node credit is
                        // bound once after a successful claim. Cloud still
                        // checks the live claim, token, and stamped origin.
                        let owner = store.agent_owners.get(&registration.agent_id)?;
                        if claimed_spawn_node_id != Some(spawn.node_id.as_str())
                            || Some(owner.user_id.as_str()) != account.user_id.as_deref()
                            || owner.workspace_id.as_deref() != Some(account.workspace_id.as_str())
                            || cloud.workspace_id.is_none()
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
                        return native::spawned_codex_identity(
                            registration,
                            spawn,
                            token,
                            &self.machine_prefix,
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
