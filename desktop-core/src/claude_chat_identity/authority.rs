//! The registration admitted before native evidence is acquired.
//!
//! A target alone is not an identity: removing and re-registering a Chat, or
//! replacing its active alias, must not lend the replacement to an old call.
//! Capture this together with its own credential in one short store read and
//! compare it again at every send and completion admission. No discovery,
//! provider read, or other external work belongs in that store read.
use agent_relay_node::relay::{
    store::{AgentAlias, GateEnrolment, Registration, SpawnOrigin, Target},
    workspace::Secret,
};
use sha2::{Digest, Sha256};

/// Memory-only identity fence. Deliberately neither Debug nor Serialize.
/// Credentials are represented only by complete digests, never retained here.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RegistrationIdentity {
    name: String,
    agent_id: String,
    target: Target,
    generation: Option<String>,
    registered_at: String,
    base_url: String,
    workspace_key: Option<[u8; 32]>,
    control_url: Option<String>,
    machine_prefix: Option<String>,
    own_token: [u8; 32],
    alias: Option<AliasIdentity>,
    route_binding: Option<String>,
    registered_target: Option<Target>,
    cleared: Option<i64>,
    archived_at: Option<String>,
    added_by_session: Option<bool>,
    auto_activated: Option<bool>,
    spawn: Option<SpawnOrigin>,
    gate: Option<GateIdentity>,
}

#[derive(Clone, PartialEq, Eq)]
struct AliasIdentity {
    name: String,
    agent_id: String,
    generation: Option<String>,
    registered_at: String,
    token: [u8; 32],
    gate: Option<GateIdentity>,
}

#[derive(Clone, PartialEq, Eq)]
struct GateIdentity {
    recovery: Option<[u8; 32]>,
    expires_at: String,
    renew_at: String,
}

fn credential(value: &Secret) -> [u8; 32] {
    Sha256::digest(value.expose().as_bytes()).into()
}

impl GateIdentity {
    fn capture(gate: &GateEnrolment) -> Self {
        Self {
            recovery: gate.recovery.as_ref().map(credential),
            expires_at: gate.expires_at.clone(),
            renew_at: gate.renew_at.clone(),
        }
    }
}

impl AliasIdentity {
    fn capture(alias: &AgentAlias) -> Self {
        Self {
            name: alias.name.clone(),
            agent_id: alias.agent_id.clone(),
            generation: alias.owner_input_generation.clone(),
            registered_at: alias.registered_at.clone(),
            token: credential(&alias.token),
            gate: alias.gate.as_ref().map(GateIdentity::capture),
        }
    }
}

impl RegistrationIdentity {
    /// `own_token` must come from the same store snapshot as `registration`,
    /// using its original name, before an active alias is resolved for send.
    pub fn capture(registration: &Registration, own_token: &Secret) -> Self {
        Self {
            name: registration.name.clone(),
            agent_id: registration.agent_id.clone(),
            target: registration.target.clone(),
            generation: registration.owner_input_generation.clone(),
            registered_at: registration.registered_at.clone(),
            base_url: registration.base_url.clone(),
            workspace_key: registration.workspace_key.as_ref().map(credential),
            control_url: registration.control_url.clone(),
            machine_prefix: registration.machine_prefix.clone(),
            own_token: credential(own_token),
            alias: registration.alias.as_ref().map(AliasIdentity::capture),
            route_binding: registration.route_binding.clone(),
            registered_target: registration.registered_target.clone(),
            cleared: registration.cleared,
            archived_at: registration.archived_at.clone(),
            added_by_session: registration.added_by_session,
            auto_activated: registration.auto_activated,
            spawn: registration.spawn.clone(),
            gate: registration.gate.as_ref().map(GateIdentity::capture),
        }
    }

    /// Compare the original registration and credential, not an alias view
    /// fetched after evidence acquisition. Display changes, a transient
    /// `missing_since` observation, and retired-alias cleanup are not a new
    /// sending identity and do not invalidate an otherwise current call.
    pub fn matches(&self, registration: &Registration, own_token: &Secret) -> bool {
        *self == Self::capture(registration, own_token)
    }
}

#[cfg(test)]
#[path = "authority/tests.rs"]
mod tests;
