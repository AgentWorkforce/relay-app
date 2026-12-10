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
    let path = state_path(core);
    let previous = setup::load(&path)?;
    let connected = binding.is_some_and(|b| installer.devin_connection_ready(b));
    let registry = installer.devin_registry();
    // Off must remain effective even when the native runtime/helper currently
    // needs repair. configure persists the stop before any registry operation.
    if preference == Some(false) {
        if let Some(old) = previous.clone() {
            setup::configure(&path, &registry, old, connected, preference)?;
            return Ok(());
        }
    }
    if !connected {
        if let Some(old) = previous {
            setup::configure(&path, &registry, old, false, preference)?;
        }
        return Ok(());
    }
    let binding = binding.ok_or_else(unavailable)?;
    if !installer.prepare_devin_helper() {
        return Err(unavailable());
    }
    let runtime = runtime::locate(&core.config().home).ok_or_else(unavailable)?;
    let generation = previous
        .as_ref()
        .filter(|old| old.scope == scope(binding))
        .map(|old| old.generation.clone())
        .unwrap_or_else(|| agent_relay_node::relay::store::random_uuid());
    let entry = setup::entry(
        &entry_id(core),
        &installer.copilot_helper(),
        &arguments(core, binding, &generation, &runtime.executable),
    );
    let choice = setup::Choice::new(scope(binding), &generation, entry)?;
    if preference.is_none()
        && previous.as_ref().is_some_and(|old| {
            old.scope == choice.scope
                && old.entry == choice.entry
                && old.enabled == (old.preference != Some(false))
        })
        && setup::registry_matches(&registry, &choice.entry)?
    {
        return Ok(());
    }
    if !runtime.signed() {
        return Err(unavailable());
    }
    setup::configure(&path, &registry, choice, true, preference)?;
    Ok(())
}

pub fn refresh_account(account: &Account, core: &Core, binding: Option<&Binding>) -> Vec<String> {
    let Some(installer) = account.mcp_config.get() else {
        return vec![];
    };
    refresh(core, installer, binding, None).err().map(|_| "Devin automatic wake-up could not be prepared. Repair the Devin connection in Settings.".into()).into_iter().collect()
}
