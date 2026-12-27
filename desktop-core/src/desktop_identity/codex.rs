//! Readiness for a Codex join refers to its original registration's receipt.
use super::{native, Identities};
use agent_relay_node::relay::store::{SessionKind, Target};
use serde_json::json;

impl Identities {
    pub(crate) fn codex_identity_accepted(&self, target: &Target) -> bool {
        let cloud = &self.plugins.cloud;
        if target.kind != SessionKind::Codex || !cloud.may_sync_identities() {
            return false;
        }
        let Some(account) = cloud.account() else {
            return false;
        };
        let generation = cloud.identity_sync_generation();
        let registration_state = || {
            self.store.read(|store| {
                let registration = store.registration_for(target)?;
                Some((
                    registration.clone(),
                    store.tokens.get(&registration.name)?.clone(),
                    store.desktop_sync_source_id.clone()?,
                    store.cloud.clone()?,
                    store.agent_owners.get(&registration.agent_id).cloned(),
                ))
            })
        };
        let Some(expected) = registration_state() else {
            return false;
        };
        let (registration, token, source, _, _) = &expected;
        let (support, _) = self.native_support(&account, generation);
        let identity = match &registration.spawn {
            Some(spawn) => {
                native::spawned_identity(registration, spawn, token, &self.machine_prefix)
            }
            None => Some(native::sending_identity(
                registration,
                token,
                &self.machine_prefix,
                support,
            )),
        };
        let Some(identity) = identity else {
            return false;
        };
        let native_session = json!({"kind": "codex", "id": target.id});
        if identity["native_session"] != native_session {
            return false;
        }
        let Some(current) = self.sync_payload(&account, generation, None) else {
            return false;
        };
        let Some(rows) = current.body["identities"].as_array() else {
            return false;
        };
        current.body["source_id"] == *source
            && rows
                .iter()
                .filter(|row| row["native_session"] == native_session)
                .count()
                == 1
            && cloud.may_sync_identities()
            && cloud.account().as_ref() == Some(&account)
            && cloud.identity_sync_generation() == generation
            && registration_state().as_ref() == Some(&expected)
            && self
                .state
                .identity_synced_in_payload(&account, generation, &current, &identity)
    }

    /// A launch receipt can prove an unbound launch independently of later
    /// roster credit. A skipped sync is still reported as a sync refusal.
    pub(crate) fn codex_launch_unverified(&self, target: &Target) -> bool {
        let account = self.plugins.cloud.account();
        let generation = self.plugins.cloud.identity_sync_generation();
        self.store.read(|store| {
            let Some(registration) = store.registration_for(target) else {
                return false;
            };
            registration.spawn.as_ref().is_some_and(|spawn| {
                spawn.owner.is_none()
                    && !account.as_ref().is_some_and(|account| {
                        self.state.receipted(
                            account,
                            generation,
                            registration,
                            spawn,
                            &self.machine_prefix,
                            store.cloud.as_ref().and_then(|c| c.workspace_id.as_deref()),
                        )
                    })
            })
        })
    }
}
