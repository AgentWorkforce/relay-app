use super::{runtime, settings, setup};
use crate::{
    account::Account,
    contract::{devin_wake::DevinWakeState, method},
    mcp_settings::Binding,
};
use agent_relay_node::relay::{
    contract::answer,
    daemon::{CallContext, Core},
    protocol::{ErrorKind, RpcError},
};
use serde_json::Value;
fn binding(core: &Core) -> Option<Binding> {
    let account = core.plugins.cloud.account()?;
    Some(Binding {
        site_url: account.site_url,
        workspace_id: account.workspace_id,
        account_id: account.user_id?,
    })
}
fn status(core: &Core, account: &Account) -> DevinWakeState {
    let pin = binding(core);
    let connected = pin.as_ref().is_some_and(|b| {
        account
            .mcp_config
            .get()
            .is_some_and(|i| i.devin_connection_ready(b))
    });
    // A settings read checks launch eligibility without changing setup or
    // traversing the installed Devin application's entire signature seal.
    let installed = runtime::locate(&core.config().home).is_some();
    let eligibility = installed.then(super::helper::launch::available);
    let available = eligibility.as_ref().is_some_and(|result| result.is_ok());
    let unavailable_detail = eligibility
        .and_then(Result::err)
        .map(|error| error.to_string())
        .unwrap_or_else(|| "Automatic wake-up requires a compatible signed Devin Desktop on macOS. It is unavailable on this platform or installation.".into());
    let saved = setup::load(&settings::state_path(core)).ok().flatten();
    let explicit_off = saved.as_ref().is_some_and(|c| c.preference == Some(false));
    let choice = saved.filter(|c| pin.as_ref().is_some_and(|b| c.scope == settings::scope(b)));
    let configured = available
        && choice.as_ref().is_some_and(|c| {
            account.mcp_config.get().is_some_and(|installer| {
                setup::registry_matches(&installer.devin_registry(), &c.entry).unwrap_or(false)
            })
        });
    let enabled = connected
        && configured
        && choice
            .as_ref()
            .is_some_and(|c| c.enabled && c.preference != Some(false));
    let detail = if explicit_off && !account.devin_dispatch.off_confirmed() {
        "Off is saved; waiting for an earlier admission to stop or confirm its write."
    } else if explicit_off {
        "Automatic wake-up is off. Human prompts, native Stop and permission controls remain available. Repair and reconnect preserve this choice."
    } else if !available {
        &unavailable_detail
    } else if !connected {
        "Connect Devin to enable automatic wake-up by default. An explicit Off choice is kept when you reconnect."
    } else if !configured {
        "Repair the Devin connection to prepare automatic wake-up."
    } else if enabled {
        "On for new Relay-enabled Devin conversations. Enable Relay-enabled Devin in Devin’s Agents settings, then open a conversation with it. Keep the chat, Devin and Agent Relay open. Stop pauses automatic work until your next prompt. Existing built-in chats receive messages at their next hook boundary."
    } else {
        "Repair the Devin connection to finish preparing automatic wake-up."
    };
    DevinWakeState {
        available,
        connected,
        configured,
        enabled,
        detail: detail.into(),
    }
}
pub async fn call(
    account: impl AsRef<Account> + Send + Sync + 'static,
    core: impl AsRef<Core> + Send + Sync + 'static,
    context: &CallContext,
    name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !matches!(
        name,
        method::DevinWakeStatus::NAME | method::DevinWakeSet::NAME
    ) {
        return None;
    }
    if name == method::DevinWakeSet::NAME {
        // Person authority is established before reading/writing a preference,
        // registry, provider state or any operating-system evidence.
        if let Err(error) =
            agent_relay_node::relay::person_guard::admit_person_control(core.as_ref(), context)
                .await
        {
            return Some(Err(error));
        }
        Some(answer::<method::DevinWakeSet, _>(raw, |params| async move {
            let account = std::sync::Arc::new(account);
            let core = std::sync::Arc::new(core);
            let setting_account = account.clone();
            let _setting = setting_account.as_ref().as_ref().devin_dispatch.setting().await;
            if !params.enabled {
                account.as_ref().as_ref().devin_dispatch.pause();
            }
            let blocking_account = account.clone();
            let blocking_core = core.clone();
            let warning = tokio::task::spawn_blocking(move || {
                let core = blocking_core.as_ref().as_ref();
                let account = blocking_account.as_ref().as_ref();
                let pin = binding(core);
                let warning = if params.enabled {
                    super::helper::launch::available().map_err(|error| {
                        RpcError::new(ErrorKind::Refused, error.to_string())
                    })?;
                    let installer = account.mcp_config.get().ok_or_else(|| {
                        RpcError::new(ErrorKind::Refused, "Devin setup is unavailable.")
                    })?;
                    settings::refresh(core, installer, pin.as_ref(), Some(true)).map_err(|_| {
                        RpcError::new(ErrorKind::Refused, "Devin automatic wake-up could not be changed. Repair the connection and try again.")
                    })?;
                    None
                } else {
                    settings::disable(core, account.mcp_config.get().map(|installer| installer.as_ref()), pin.as_ref()).map_err(|_| {
                        RpcError::new(ErrorKind::Refused, "Automatic wake-up could not be saved off. Earlier automatic work may still be completing.")
                    })?
                };
                Ok::<_, RpcError>(warning)
            }).await.map_err(|_| RpcError::new(ErrorKind::Refused, "Devin setup could not complete."))??;
            if params.enabled {
                account.as_ref().as_ref().devin_dispatch.resume();
            } else {
                let draining_account = account.clone();
                let draining_core = core.clone();
                tokio::task::spawn_blocking(move || super::api::drain_off(
                    draining_account.as_ref().as_ref(), draining_core.as_ref().as_ref(), std::time::Duration::from_secs(30),
                )).await.unwrap_or(Err(())).map_err(|_| RpcError::new(ErrorKind::Refused,
                    "Automatic wake-up is saved off, but earlier automatic work has not confirmed cancellation or its write boundary. Keep Agent Relay and Devin open and check again."))?;
            }
            // Read again after the fence; a snapshot taken before draining
            // cannot confirm the current setting or registry state.
            let mut state = tokio::task::spawn_blocking(move || {
                status(core.as_ref().as_ref(), account.as_ref().as_ref())
            }).await.map_err(|_| RpcError::new(ErrorKind::Refused, "Devin status is unavailable."))?;
            if let Some(warning) = warning {
                state.detail.push(' ');
                state.detail.push_str(&warning);
            }
            Ok(state)
        }).await)
    } else {
        Some(
            answer::<method::DevinWakeStatus, _>(raw, |_| async move {
                tokio::task::spawn_blocking(move || status(core.as_ref(), account.as_ref()))
                    .await
                    .map_err(|_| RpcError::new(ErrorKind::Refused, "Devin status is unavailable."))
            })
            .await,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::{
        daemon::{Config, Plugins},
        paths::CorePaths,
        sessions::{CallerMiss, DiscoveredSession, SessionDirectory},
    };
    use std::sync::Arc;
    struct AgentCaller;
    impl SessionDirectory for AgentCaller {
        fn sessions(&self) -> Vec<DiscoveredSession> {
            vec![]
        }
        fn caller(&self, _: i32) -> Result<DiscoveredSession, CallerMiss> {
            Err(CallerMiss::Unattributed)
        }
    }
    fn fixture(home: &std::path::Path) -> (Arc<Core>, Arc<Account>) {
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.into(),
            app_data_dir: home.join("app-data"),
            env: Default::default(),
            version: "test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let account = Arc::new(Account::new(
            &Default::default(),
            &config.app_data_dir,
            Arc::new(crate::history::uploader::Uploader::new(Arc::new(
                crate::history::uploader::ProcessRunner::new(home.join("no-probe")),
            ))),
        ));
        (
            Core::with_plugins(
                config,
                Plugins {
                    sessions: Arc::new(AgentCaller),
                    ..Plugins::default()
                },
            )
            .0,
            account,
        )
    }
    #[tokio::test]
    async fn an_agent_cannot_change_the_persons_choice_even_with_invalid_parameters() {
        let root = tempfile::tempdir().unwrap();
        let (core, account) = fixture(root.path());
        let context = CallContext {
            peer_pid: Some(4101),
            connection_id: Some(1),
        };
        let error = call(
            account.clone(),
            core.clone(),
            &context,
            method::DevinWakeSet::NAME,
            serde_json::json!({"enabled":"malformed"}),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert!(
            error.message.contains("comes from inside an agent"),
            "{error:?}"
        );
        assert!(!settings::state_path(&core).exists());
        assert!(!root.path().join(".windsurf").exists());
    }
    #[cfg(unix)]
    #[test]
    fn off_persists_without_a_runtime_installer_or_connected_binding() {
        let root = tempfile::tempdir().unwrap();
        let (core, account) = fixture(root.path());
        assert!(account.mcp_config.get().is_none());
        assert!(settings::disable(&core, None, None).unwrap().is_none());
        let choice = setup::load(&settings::state_path(&core)).unwrap().unwrap();
        assert_eq!(choice.preference, Some(false));
        assert!(!choice.enabled);
        assert!(!root.path().join(".windsurf").exists());
        let state = status(&core, &account);
        assert!(!state.enabled);
        assert!(state.detail.starts_with("Automatic wake-up is off."));
        let lost_binding = Binding {
            site_url: "https://example.test".into(),
            workspace_id: "lost-workspace".into(),
            account_id: "lost-account".into(),
        };
        settings::disable(&core, None, Some(&lost_binding)).unwrap();
        assert_eq!(
            setup::load(&settings::state_path(&core))
                .unwrap()
                .unwrap()
                .preference,
            Some(false)
        );
    }
    #[cfg(unix)]
    #[test]
    fn a_registry_failure_reports_applied_off_with_its_warning() {
        let root = tempfile::tempdir().unwrap();
        let (core, _) = fixture(root.path());
        let local = agent_relay_node::relay::local::LocalConfig::from_env(&|_| None, root.path());
        let installer = crate::mcp_settings::Installer::new(
            root.path().into(),
            local.codex,
            local.claude,
            local.opencode,
        );
        let registry = installer.devin_registry();
        std::fs::create_dir_all(registry.parent().unwrap()).unwrap();
        std::fs::write(&registry, b"not a registry").unwrap();
        let warning = settings::disable(&core, Some(&installer), None)
            .unwrap()
            .unwrap();
        assert!(warning.contains("off"));
        assert!(warning.contains("registry"));
        let choice = setup::load(&settings::state_path(&core)).unwrap().unwrap();
        assert_eq!(choice.preference, Some(false));
        assert!(!choice.enabled);
        assert_eq!(std::fs::read(&registry).unwrap(), b"not a registry");
    }
    #[tokio::test]
    async fn status_does_not_prepare_a_registry_or_change_the_preference() {
        let root = tempfile::tempdir().unwrap();
        let (core, account) = fixture(root.path());
        let answer = call(
            account.clone(),
            core.clone(),
            &CallContext::default(),
            method::DevinWakeStatus::NAME,
            serde_json::json!({}),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(answer["connected"], false);
        assert_eq!(answer["enabled"], false);
        assert!(!settings::state_path(&core).exists());
        assert!(!root.path().join(".windsurf").exists());
    }
}
