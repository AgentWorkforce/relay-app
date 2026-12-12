//! Default-on setup follows the existing connected-provider lifecycle. This
//! module writes no credentials and never changes messaging or access policy.
use super::{runtime, setup};
use crate::{
    account::Account,
    mcp_settings::{Binding, Installer},
};
use agent_relay_node::relay::{daemon::Core, outbound, peer};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
};

pub fn state_path(core: &Core) -> PathBuf {
    core.config().app_data_dir.join("devin-wake.json")
}
pub fn scope(binding: &Binding) -> setup::Scope {
    setup::Scope {
        site: binding.site_url.clone(),
        workspace: binding.workspace_id.clone(),
        account: binding.account_id.clone(),
    }
}
pub fn entry_id(core: &Core) -> String {
    let digest = Sha256::digest(core.config().app_data_dir.as_os_str().as_encoded_bytes());
    format!("agent-relay-devin-{:x}", digest)[..34].into()
}
pub fn arguments(core: &Core, binding: &Binding, generation: &str, runtime: &Path) -> Vec<String> {
    let config = core.config();
    let socket = outbound::default_socket(
        &|key| config.env.get(key).cloned(),
        &config.app_data_dir,
        peer::current_uid(),
    );
    vec![
        "devin-acp".into(),
        "--site".into(),
        binding.site_url.clone(),
        "--workspace".into(),
        binding.workspace_id.clone(),
        "--account".into(),
        binding.account_id.clone(),
        "--generation".into(),
        generation.into(),
        "--runtime".into(),
        runtime.to_string_lossy().into_owned(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
    ]
}
fn unavailable() -> io::Error {
    io::Error::other("Automatic wake-up requires a compatible signed Devin Desktop on macOS.")
}

fn check_launch_choice(
    preference: Option<bool>,
    previous: Option<&setup::Choice>,
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    if preference.or_else(|| previous.and_then(|old| old.preference)) == Some(false) {
        return Ok(());
    }
    check()
}

/// `preference == None` is repair/reconnect, never a reset of the person's Off.
/// Status reads must not call this method.
pub fn refresh(
    core: &Core,
    installer: &Installer,
    binding: Option<&Binding>,
    preference: Option<bool>,
) -> io::Result<()> {
    if !cfg!(target_os = "macos") {
        return if preference.is_some() {
            Err(unavailable())
        } else {
            Ok(())
        };
    }
    if preference == Some(false) {
        return disable(core, Some(installer), binding).map(|_| ());
    }
    let path = state_path(core);
    let connected = binding.is_some_and(|b| installer.devin_connection_ready(b));
    if !connected && setup::load(&path)?.is_none() {
        return if preference == Some(true) {
            Err(unavailable())
        } else {
            Ok(())
        };
    }
    let registry = installer.devin_registry();
    setup::configure_with(&path, Some(&registry), connected, preference, |previous| {
        if !connected {
            return previous.cloned().ok_or_else(unavailable);
        }
        let binding = binding.ok_or_else(unavailable)?;
        // An explicit Off remains repairable without launch eligibility.
        // Check before helper/registry writes, including the reuse shortcut.
        check_launch_choice(preference, previous, super::helper::launch::available)?;
        if !installer.prepare_devin_helper() {
            return Err(unavailable());
        }
        let runtime = runtime::locate(&core.config().home).ok_or_else(unavailable)?;
        let generation = previous
            .filter(|old| old.scope == scope(binding))
            .map(|old| old.generation.clone())
            .unwrap_or_else(agent_relay_node::relay::store::random_uuid);
        let entry = setup::entry(
            &entry_id(core),
            &installer.copilot_helper(),
            &arguments(core, binding, &generation, &runtime.executable),
        );
        let choice = setup::Choice::new(scope(binding), &generation, entry)?;
        if preference.is_none()
            && previous.is_some_and(|old| {
                old.scope == choice.scope
                    && old.entry == choice.entry
                    && old.enabled == (old.preference != Some(false))
            })
            && setup::registry_matches(&registry, &choice.entry)?
        {
            return Ok(choice);
        }
        if !runtime.signed() {
            return Err(unavailable());
        }
        Ok(choice)
    })?;
    Ok(())
}

/// Persist an explicit Off without requiring a provider, helper or runtime.
/// Registry cleanup is ancillary: a saved Off is still successful, with a
/// diagnostic returned to the caller if the registry cannot be repaired.
pub fn disable(
    core: &Core,
    installer: Option<&Installer>,
    binding: Option<&Binding>,
) -> io::Result<Option<String>> {
    let path = state_path(core);
    let registry = installer.map(Installer::devin_registry);
    let connected = installer.is_some_and(|i| binding.is_some_and(|b| i.devin_connection_ready(b)));
    let installed = connected && setup::load(&path)?.is_some();
    let result = setup::configure_with(
        &path,
        registry.as_deref(),
        installed,
        Some(false),
        |previous| {
            if let Some(previous) = previous {
                return Ok(previous.clone());
            }
            // A disconnected choice is only a durable preference, never an
            // activation authority. A later connected refresh supplies scope
            // and runtime under the same setup lock.
            let scope = binding.map(scope).unwrap_or_else(|| setup::Scope {
                site: "unbound".into(),
                workspace: "unbound".into(),
                account: "unbound".into(),
            });
            setup::Choice::new(
                scope,
                &agent_relay_node::relay::store::random_uuid(),
                setup::entry(&entry_id(core), Path::new(""), &[]),
            )
        },
    );
    match result {
        Ok(_) => Ok(None),
        Err(error) => {
            if setup::load(&path)?.is_some_and(|c| !c.enabled && c.preference == Some(false)) {
                Ok(Some(format!(
                    "Automatic wake-up is off. The Devin registry still needs repair: {error}"
                )))
            } else {
                Err(error)
            }
        }
    }
}

pub fn refresh_account(account: &Account, core: &Core, binding: Option<&Binding>) -> Vec<String> {
    let Some(installer) = account.mcp_config.get() else {
        return vec![];
    };
    refresh(core, installer, binding, None).err().map(|_| "Devin automatic wake-up could not be prepared. Repair the Devin connection in Settings.".into()).into_iter().collect()
}

#[cfg(test)]
mod eligibility_tests;
