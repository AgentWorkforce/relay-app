//! Build the wire snapshot and keep the provenance used by Claude proofs.
use super::{claude, native, owner_matches, verified_as_account_workspace, Identities};
use agent_relay_node::relay::{
    cloud_session::{AgentOwner, CloudAccount},
    spawn::node::NODE_FILE,
    state::{SpawnClaimState, SpawnState, SpawnStatus, Verification},
    store::{CloudWorkspace, Registration, SpawnOrigin, Store, Target},
    workspace::{Secret, Workspace},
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

    fn id_for_workspace(
        &self,
        active: Option<&Workspace>,
        cloud: &CloudWorkspace,
        verified: bool,
    ) -> Option<&str> {
        let key = match active {
            Some(workspace)
                if workspace.base_url == cloud.base_url
                    && (workspace.key == cloud.key || verified) =>
            {
                &workspace.key
            }
            Some(_) => return None,
            None => &cloud.key,
        };
        self.matches_workspace(&cloud.base_url, key)
            .then_some(self.node_id.as_str())
    }

    fn matches_workspace(&self, base_url: &str, key: &Secret) -> bool {
        let digest = format!("{:x}", Sha256::digest(key.expose().as_bytes()));
        self.base_url == base_url && self.workspace == digest[..16]
    }
}

fn registration_matches_workspace(
    registration: &Registration,
    active: Option<&Workspace>,
    cloud: &CloudWorkspace,
    verified: bool,
) -> bool {
    if registration.base_url != cloud.base_url {
        return false;
    }
    let key = registration.workspace_key.as_ref().or_else(|| {
        active
            .filter(|workspace| workspace.base_url == registration.base_url)
            .map(|workspace| &workspace.key)
    });
    key == Some(&cloud.key) || (verified && key == active.map(|workspace| &workspace.key))
}

/// Whether another registration on the same relay holds a name on this
/// automatic row. Match Core's alias resolver: a current claim beats a
/// forwarding alias, a manual current claim beats an automatic one, and
/// automatic current claims are ordered by time, then Relaycast agent id.
pub(super) fn claims_another(store: &Store, registration: &Registration, row: &Value) -> bool {
    if registration.auto_activated != Some(true) {
        return false;
    }
    let name = row["name"].as_str();
    let address = row["address"]
        .as_str()
        .and_then(|address| address.split_once('@'))
        .map(|(name, _)| name);
    [name, address].into_iter().flatten().any(|name| {
        let Some(own) = current_claim(registration, name) else {
            return false;
        };
        store.registrations.iter().any(|other| {
            other.target != registration.target
                && other.base_url == registration.base_url
                && current_claim(other, name)
                    .is_some_and(|claim| other.auto_activated != Some(true) || claim > own)
        })
    })
}

/// Core compares whole milliseconds. An unreadable time sorts below a valid
/// one, and equal or both unreadable times use the id of the exact name.
fn current_claim<'a>(registration: &'a Registration, name: &str) -> Option<(Option<i64>, &'a str)> {
    let (registered_at, agent_id) = match registration.alias.as_ref() {
        Some(alias) if alias.name == name => (&alias.registered_at, &alias.agent_id),
        _ if registration.name == name => (&registration.registered_at, &registration.agent_id),
        _ => return None,
    };
    let at = chrono::DateTime::parse_from_rfc3339(registered_at)
        .ok()
        .map(|time| time.timestamp_millis());
    Some((at, agent_id))
}

/// A later node claim must never transfer an existing worker to a new owner.
/// Require both the original spawn binding and the current account credit.
fn spawn_matches_owner(
    spawn: &SpawnOrigin,
    owner: &AgentOwner,
    account: &CloudAccount,
    cloud: &CloudWorkspace,
    claimed_node: Option<&str>,
    receipted: bool,
) -> bool {
    !spawn.gate_launch
        && claimed_node == Some(spawn.node_id.as_str())
        && Some(owner.user_id.as_str()) == account.user_id.as_deref()
        && owner.workspace_id.as_deref() == Some(account.workspace_id.as_str())
        && cloud.workspace_id.is_some()
        && match &spawn.owner {
            Some(bound) => {
                bound.user_id == owner.user_id
                    && bound.workspace_id == account.workspace_id
                    && cloud.workspace_id.as_deref() == Some(bound.relay_workspace_id.as_str())
            }
            None => receipted,
        }
}

struct WorkerContext<'a> {
    owner: &'a AgentOwner,
    account: &'a CloudAccount,
    generation: u64,
    cloud: &'a CloudWorkspace,
    claimed_node: Option<&'a str>,
    support: native::Support,
}

impl Identities {
    /// The GET supplies no worker credentials. Ask only for the locally
    /// enrolled live node, never a node named by a caller.
    pub(super) fn receipt_queries(&self) -> Option<(String, Vec<String>)> {
        let node =
            SpawnNodeEnrollment::live_claimed(&self.status().spawn?, &self.config.app_data_dir)?;
        let ids = self.store.read(|store| {
            store
                .registrations
                .iter()
                .filter_map(|reg| {
                    let s = reg.spawn.as_ref()?;
                    (reg.missing_since.is_none()
                        && !s.gate_launch
                        && s.taken_over_at.is_none()
                        && s.node_id == node.node_id
                        && matches!(s.harness.as_str(), "codex" | "claude")
                        && (1..=256).contains(&s.invocation_id.len()))
                    .then(|| s.invocation_id.clone())
                })
                .collect::<std::collections::BTreeSet<_>>()
        });
        (!ids.is_empty()).then(|| (node.node_id, ids.into_iter().collect()))
    }

    /// The account may already have negotiated capabilities before this
    /// worker was launched. Refresh missing evidence on the first native
    /// call rather than waiting for the periodic link refresh.
    pub(crate) async fn refresh_worker_receipt(&self, target: &Target) {
        let Some(account) = self.plugins.cloud.account() else {
            return;
        };
        let generation = self.plugins.cloud.identity_sync_generation();
        let missing = self.store.read(|store| {
            let Some(reg) = store.registration_for(target) else {
                return false;
            };
            let Some(spawn) = reg.spawn.as_ref() else {
                return false;
            };
            !spawn.gate_launch
                && spawn.taken_over_at.is_none()
                && reg.missing_since.is_none()
                && (spawn.owner.is_none() || spawn.harness == "claude")
                && !self.state.receipted(
                    &account,
                    generation,
                    reg,
                    spawn,
                    &self.machine_prefix,
                    store.cloud.as_ref().and_then(|c| c.workspace_id.as_deref()),
                )
        });
        if missing && self.receipt_queries().is_some() {
            self.refresh_mcp_links().await;
        }
    }

    fn worker_rows(
        &self,
        registration: &Registration,
        spawn: &SpawnOrigin,
        token: &Secret,
        context: WorkerContext<'_>,
    ) -> Option<Vec<Value>> {
        let WorkerContext {
            owner,
            account,
            generation,
            cloud,
            claimed_node,
            support,
        } = context;
        let receipted = self.state.receipted(
            account,
            generation,
            registration,
            spawn,
            &self.machine_prefix,
            cloud.workspace_id.as_deref(),
        );
        if !spawn_matches_owner(spawn, owner, account, cloud, claimed_node, receipted) {
            return None;
        }
        // Scoped workers keep their launch credential even when Cloud supports
        // credential-bound Claude proofs. They cannot adopt an active alias.
        if spawn.harness == "claude"
            && (!receipted || !support.claude || registration.alias.is_some())
        {
            return None;
        }
        Some(vec![native::spawned_identity(
            registration,
            spawn,
            token,
            &self.machine_prefix,
        )?])
    }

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
            .filter(|_| support.spawned_native_session)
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
                node.id_for_workspace(
                    active_workspace.as_ref(),
                    cloud,
                    active_is_account_workspace,
                )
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
                    if !registration_matches_workspace(
                        registration,
                        active_workspace.as_ref(),
                        cloud,
                        active_is_account_workspace,
                    ) {
                        return None;
                    }
                    if let Some(spawn) = &registration.spawn {
                        let rows = self.worker_rows(
                            registration,
                            spawn,
                            token,
                            WorkerContext {
                                owner: store.agent_owners.get(&registration.agent_id)?,
                                account,
                                generation,
                                cloud,
                                claimed_node: claimed_spawn_node_id,
                                support,
                            },
                        )?;
                        if let Some(sender) = claude::Sender::from_rows(
                            registration,
                            &self.machine_prefix,
                            support,
                            &rows,
                        ) {
                            claude_senders.push(sender);
                        }
                        return Some(rows);
                    }
                    let mut rows =
                        native::identities(registration, token, &self.machine_prefix, support);
                    rows.retain(|row| !claims_another(store, registration, row));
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
