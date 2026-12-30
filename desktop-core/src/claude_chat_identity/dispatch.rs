//! The queued native call stays in Core until its provider witness exists.
use super::{
    evidence::Expected,
    peer::{self, Expected as PeerExpected, SystemSignatures},
    provider::{self, Login, ProviderAccount, Reader, Witnessed},
    registry::{Registry, Scope, Taken},
    transport::{Host, Pending, Transport},
};
use agent_relay_node::relay::{
    daemon::Core,
    outbound::{Outbound, OutboundError, Request, VerifiedNativeSend},
    process::SystemProcesses,
    sessions::DiscoveredSession,
    store::SessionKind,
};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(30);
const MAX_CANDIDATES: usize = 16;

#[derive(Default)]
pub(crate) struct Manager(OnceLock<Arc<Runtime>>);

struct Selection {
    login: Arc<crate::subscription_usage::ClaudeLogin>,
    provider: ProviderAccount,
}

struct Runtime {
    core: Weak<Core>,
    registry: Arc<Registry>,
    transport: OnceLock<Transport>,
    selection: Mutex<Option<Selection>>,
    // Kept across calls so native calls share the ordinary outbound rate gate.
    // Account shutdown clears this handle before Core is dropped.
    outbound: Mutex<Option<Arc<Outbound>>>,
}

struct NativeHost(Weak<Runtime>);

fn refused() -> OutboundError {
    OutboundError::new(409, "claude_chat_native_unavailable",
        "Agent Relay could not verify this native Chat call. No new send was dispatched. Do not repeat an ambiguous send.")
}

fn shared(core: &Core) -> bool {
    agent_relay_node::relay::claude_dirs::cloud_sessions_shared(
        &|key| core.config.env.get(key).cloned(),
        &core.config.home,
    )
}

fn reader(core: &Arc<Core>) -> Reader {
    let core = Arc::downgrade(core);
    Reader::consented(Arc::new(move || {
        core.upgrade().is_some_and(|core| shared(&core))
    }))
}

fn witness_reader(
    core: &Arc<Core>,
    provider: &ProviderAccount,
    taken: &Arc<Taken>,
    peer: peer::Incarnation,
    deadline: Instant,
) -> Reader {
    let core = Arc::downgrade(core);
    let provider = provider.clone();
    let taken = taken.clone();
    Reader::consented(Arc::new(move || {
        let now = Instant::now();
        now < deadline
            && peer_live(&peer)
            && core.upgrade().is_some_and(|core| {
                scope(&core, &provider).is_some_and(|current| taken.is_current(&current, now))
            })
    }))
}

fn identify_origin(mut value: Value, site: &str, workspace: &str) -> Value {
    let endpoint = crate::mcp_settings::claude_plugin::claude_chat_plugin(site)
        .map(|plugin| format!(" Matching remote connector: {}.", plugin.endpoint))
        .unwrap_or_default();
    let destination = format!("Relay site: {site}. Relay workspace: {workspace}.{endpoint}");
    if let Some(tools) = value
        .pointer_mut("/result/tools")
        .and_then(Value::as_array_mut)
    {
        for tool in tools {
            if let Some(description) = tool.get_mut("description") {
                if let Some(text) = description.as_str() {
                    *description = Value::String(format!("{text} {destination}"));
                }
            }
        }
    }
    if value.pointer("/result/serverInfo").is_some() {
        value["result"]["instructions"] = json!(format!("{destination} This native helper sends only in this workspace. Use it only when the intended Relay instance and workspace match."));
    }
    value
}

#[cfg(test)]
mod origin_tests {
    use super::*;

    #[test]
    fn native_tools_and_initialization_name_the_selected_origin() {
        let site = "https://app.agentrelay.com";
        let tools = identify_origin(
            json!({"result":{"tools":[super::super::transport::tool()]}}),
            site,
            "workspace-test",
        );
        assert!(tools["result"]["tools"][0]["description"]
            .as_str()
            .unwrap()
            .contains(site));
        let description = tools["result"]["tools"][0]["description"].as_str().unwrap();
        assert!(description.contains("workspace-test"));
        assert!(description
            .contains("https://api.public.agentrelay.com/cloud/api/v1/mcp/shared-sessions"));
        let init = identify_origin(
            json!({"result":{"serverInfo":{"name":"native"}}}),
            site,
            "workspace-test",
        );
        assert!(init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains(site));
        let error = json!({"error":{"message":"refused"}});
        assert_eq!(
            identify_origin(error.clone(), site, "workspace-test"),
            error
        );
    }
}

fn login(core: &Core) -> Option<crate::subscription_usage::ClaudeLogin> {
    if !shared(core) || crate::account::client_profile(core.config()).is_some() {
        // Development provider profiles must never reach the real provider login.
        return None;
    }
    selected_login(
        &core.config.home,
        &crate::history::probe::remote_sources::claude_cloud::system_keychain(),
        chrono::Utc::now().timestamp_millis(),
    )
}

/// Use the same provider selection as the opted-in history connector. On
/// macOS an old, empty credentials file can coexist with Claude Code's current
/// Keychain login. A selected source that cannot be read or parsed still
/// refuses; this never tries another login after that failure.
fn selected_login(
    home: &std::path::Path,
    keychain: &crate::history::probe::remote_sources::claude_cloud::Keychain,
    now_ms: i64,
) -> Option<crate::subscription_usage::ClaudeLogin> {
    use crate::history::probe::remote_sources::claude_cloud::{self, Ask, Login};
    let bytes = match claude_cloud::choose(home, keychain.source(), now_ms) {
        Login::File => std::fs::read(claude_cloud::credentials_path(home)).ok()?,
        Login::Keychain => keychain.read(Ask::Pass).ok()?,
        _ => return None,
    };
    crate::subscription_usage::parse_claude_login(&bytes, now_ms).ok()
}

#[cfg(test)]
#[path = "dispatch/login_tests.rs"]
mod login_tests;

fn scope(core: &Core, provider: &ProviderAccount) -> Option<Scope> {
    if !core.plugins.cloud.may_sync_identities() || !shared(core) {
        return None;
    }
    let account = core.plugins.cloud.account()?;
    let current = login(core)?;
    if current.fingerprint() != provider.login {
        return None;
    }
    Some(Scope {
        site: account.site_url,
        user: account.user_id?,
        workspace: account.workspace_id,
        generation: core.plugins.cloud.identity_sync_generation(),
        // Bind the complete credential digest, not a truncated generation.
        provider_account: format!(
            "{}:{}:{}",
            provider.account,
            provider.organization,
            hex(&provider.login)
        ),
        provider_generation: 0,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn server(core: &Core) -> String {
    format!(
        "{}-native-chat",
        agent_relay_node::relay::hosted_mcp::server_for(core.config())
    )
}

fn expected(core: &Core, binding: &crate::mcp_settings::Binding) -> Option<PeerExpected> {
    let account = core
        .plugins
        .account
        .as_ref()?
        .clone()
        .as_any()
        .downcast::<crate::account::Account>()
        .ok()?;
    let installer = account.mcp_config.get()?;
    if !installer.claude_chat_selected(binding) {
        return None;
    }
    Some(PeerExpected {
        helper: installer.copilot_helper(),
        arguments: installer.claude_chat_arguments(binding),
    })
}

fn peer_live(peer: &peer::Incarnation) -> bool {
    use agent_relay_node::relay::process::ProcessTable;
    let table = SystemProcesses::default();
    [Some(peer.helper), peer.launcher, Some(peer.runtime)]
        .into_iter()
        .flatten()
        .all(|(pid, start)| {
            table.process(pid).is_some_and(|p| p.start == start) && !table.zombie(pid)
        })
}

impl Manager {
    fn runtime(&self, core: &Arc<Core>) -> Arc<Runtime> {
        self.0
            .get_or_init(|| {
                let runtime = Arc::new(Runtime {
                    core: Arc::downgrade(core),
                    registry: Arc::new(Registry::default()),
                    transport: OnceLock::new(),
                    selection: Mutex::new(None),
                    outbound: Mutex::new(None),
                });
                let host = Arc::new(NativeHost(Arc::downgrade(&runtime)));
                let _ = runtime
                    .transport
                    .set(Transport::new(runtime.registry.clone(), host));
                runtime
            })
            .clone()
    }

    pub fn invalidate(&self) {
        if let Some(runtime) = self.0.get() {
            runtime.registry.invalidate();
            if let Some(transport) = runtime.transport.get() {
                transport.invalidate();
            }
            if let Ok(mut selection) = runtime.selection.lock() {
                *selection = None;
            }
            if let Ok(mut outbound) = runtime.outbound.lock() {
                *outbound = None;
            }
        }
    }

    pub async fn route(
        &self,
        outbound: &Outbound,
        pid: i32,
        uid: u32,
        request: &Request,
    ) -> Result<Value, OutboundError> {
        let core = &outbound.core;
        if uid != agent_relay_node::relay::peer::current_uid() || request.body.len() > 1 << 20 {
            return Err(refused());
        }
        let value: Value = serde_json::from_slice(&request.body).map_err(|_| refused())?;
        let binding: crate::mcp_settings::Binding =
            serde_json::from_value(value["binding"].clone()).map_err(|_| refused())?;
        if !crate::copilot_dispatch::binding_current(core, &binding) {
            return Err(refused());
        }
        let expected = expected(core, &binding).ok_or_else(refused)?;
        let peer = peer::verify(
            &SystemProcesses::default(),
            &SystemSignatures,
            &expected,
            pid,
            uid,
        )
        .map_err(|_| refused())?;
        let runtime = self.runtime(core);
        // Only a tool call needs the provider login/profile. Initialization and
        // close must remain usable while the provider is signed out.
        if value["request"]["method"] == "tools/call" {
            let core = core.clone();
            let selection = tokio::task::spawn_blocking(move || {
                let login = Arc::new(login(&core)?);
                let provider = reader(&core).profile(login.as_ref()).ok()?;
                Some(Selection { login, provider })
            })
            .await
            .ok()
            .flatten()
            .ok_or_else(refused)?;
            if !crate::copilot_dispatch::binding_current(&outbound.core, &binding)
                || scope(&outbound.core, &selection.provider).is_none()
            {
                return Err(refused());
            }
            let mut slot = runtime.selection.lock().map_err(|_| refused())?;
            if slot
                .as_ref()
                .is_some_and(|old| old.provider != selection.provider)
            {
                runtime.registry.invalidate();
            }
            *slot = Some(selection);
        }
        let transport = runtime.transport.get().ok_or_else(refused)?;
        transport.retain_live(|incarnation| {
            use agent_relay_node::relay::process::ProcessTable;
            SystemProcesses::default()
                .process(incarnation.helper.0)
                .is_some_and(|p| p.start == incarnation.helper.1)
        });
        transport
            .handle(peer.incarnation(), &request.body, Instant::now())
            .map(|value| {
                identify_origin(
                    value.unwrap_or(Value::Null),
                    &binding.site_url,
                    &binding.workspace_id,
                )
            })
            .map_err(|_| refused())
    }
}

impl Host for NativeHost {
    fn scope(&self) -> Option<Scope> {
        let runtime = self.0.upgrade()?;
        let core = runtime.core.upgrade()?;
        let selection = runtime.selection.lock().ok()?;
        scope(&core, &selection.as_ref()?.provider)
    }
    fn server(&self) -> String {
        self.0
            .upgrade()
            .and_then(|runtime| runtime.core.upgrade())
            .map_or_else(String::new, |core| server(&core))
    }
    fn pending(&self, pending: Pending) {
        if let Some(runtime) = self.0.upgrade() {
            tokio::spawn(async move {
                runtime.verify_and_send(pending).await;
            });
        }
    }
    fn retired(&self, digest: [u8; 32]) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.registry.cancel(&digest);
        }
    }
}

impl Runtime {
    fn outbound(&self, core: &Arc<Core>) -> Option<Arc<Outbound>> {
        let mut slot = self.outbound.lock().ok()?;
        if let Some(outbound) = slot.as_ref() {
            return Some(outbound.clone());
        }
        let direct = core.plugins.relay_send.as_ref()?.direct_delivery.clone();
        let outbound = Arc::new(Outbound::new(core.clone(), direct));
        *slot = Some(outbound.clone());
        Some(outbound)
    }

    async fn verify_and_send(self: Arc<Self>, pending: Pending) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        let Ok(taken) = self.registry.take_for_verification(
            &pending.digest,
            pending.connection,
            &pending.scope,
            Instant::now(),
        ) else {
            return;
        };
        let taken = Arc::new(taken);
        let Some((login, provider)) = self.selection.lock().ok().and_then(|slot| {
            let selected = slot.as_ref()?;
            Some((selected.login.clone(), selected.provider.clone()))
        }) else {
            return;
        };
        let Some(account) = core.plugins.cloud.account() else {
            return;
        };
        let Some(user) = account.user_id else {
            return;
        };
        let binding = crate::mcp_settings::Binding {
            site_url: account.site_url,
            workspace_id: account.workspace_id,
            account_id: user,
        };
        let Some(expected) = expected(&core, &binding) else {
            return;
        };
        let targets = core.store.read(|store| {
            store
                .registrations
                .iter()
                .filter(|r| {
                    r.target.kind == SessionKind::ClaudeCloud
                        && provider::session_valid(&r.target.id)
                })
                .map(|r| r.target.clone())
                .filter(|target| {
                    core.plugins
                        .sessions
                        .find_session(target)
                        .is_some_and(|s| s.live)
                })
                .collect::<Vec<_>>()
        });
        if targets.is_empty() || targets.len() > MAX_CANDIDATES {
            return;
        }
        let deadline = pending.issued_at + BUDGET;
        loop {
            if !scope(&core, &provider)
                .is_some_and(|current| taken.is_current(&current, Instant::now()))
            {
                return;
            }
            let mut found = None;
            for target in &targets {
                if Instant::now() >= deadline
                    || !scope(&core, &provider)
                        .is_some_and(|current| taken.is_current(&current, Instant::now()))
                    || !peer_live(&pending.peer)
                {
                    return;
                }
                let Some(session) = core
                    .plugins
                    .sessions
                    .find_session(target)
                    .filter(|s| s.live)
                else {
                    return;
                };
                let reader_login = login.clone();
                let reader_provider = provider.clone();
                let target_id = target.id.clone();
                let tool = taken.call.native_tool.clone();
                let args = taken.call.arguments.clone();
                let digest = pending.digest;
                let reader = witness_reader(&core, &provider, &taken, pending.peer, deadline);
                let read = tokio::task::spawn_blocking(move || {
                    reader.witness(
                        reader_login.as_ref(),
                        &reader_provider,
                        &Expected {
                            session: &target_id,
                            native_tool: &tool,
                            arguments: &args,
                            receipt_digest: digest,
                        },
                    )
                });
                let result =
                    tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), read)
                        .await;
                match result {
                    Ok(Ok(Ok(Witnessed::Found(_)))) if found.is_none() => found = Some(session),
                    Ok(Ok(Ok(Witnessed::Waiting))) => {}
                    _ => return, // failed/incomplete/ambiguous reads never choose a sender
                }
            }
            if let Some(session) = found {
                let Some(outbound) = self.outbound(&core) else {
                    return;
                };
                let request = taken
                    .call
                    .arguments
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                let key = format!("native-chat-v1-{}", hex(&pending.digest));
                let proof = Proof(Arc::new(VerifiedCall {
                    taken,
                    provider,
                    expected,
                    binding,
                    peer: pending.peer,
                    session: session.clone(),
                    key: key.clone(),
                }));
                let answer = outbound
                    .send_verified_native(proof.clone(), &request, key.clone())
                    .await;
                // The completed call is never resent. Only a payload-free result
                // receipt goes back to its already-verified native destination.
                let result = match answer {
                    Ok(value) => json!({"state":"completed", "from":value["from"],
                        "from_address":value["from_address"], "message_id":value["message_id"], "to":value["to"]}),
                    Err(_) => {
                        json!({"state":"unconfirmed", "instruction":"Do not repeat an ambiguous send."})
                    }
                };
                if proof.current_session(&core, &request, &key).is_err() {
                    return;
                }
                let text = format!("[Agent Relay native tool completion]\n{}\nThis completes the pending send_relay_message call. Do not send it again.", result);
                core.plugins.injector.inject(&session.target, &key, &text);
                return;
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    }
}

#[derive(Clone)]
struct Proof(Arc<VerifiedCall>);

struct VerifiedCall {
    taken: Arc<Taken>,
    provider: ProviderAccount,
    expected: PeerExpected,
    binding: crate::mcp_settings::Binding,
    session: DiscoveredSession,
    key: String,
    peer: peer::Incarnation,
}

impl VerifiedNativeSend for Proof {
    fn current_session(
        &self,
        core: &Core,
        request: &Map<String, Value>,
        key: &str,
    ) -> Result<DiscoveredSession, OutboundError> {
        let call = &self.0;
        let current = scope(core, &call.provider).ok_or_else(refused)?;
        if key != call.key
            || call.taken.call.arguments != Value::Object(request.clone())
            || !call.taken.is_current(&current, Instant::now())
            || !crate::copilot_dispatch::binding_current(core, &call.binding)
        {
            return Err(refused());
        }
        let current_expected = expected(core, &call.binding).ok_or_else(refused)?;
        if current_expected.helper != call.expected.helper
            || current_expected.arguments != call.expected.arguments
        {
            return Err(refused());
        }
        let workspace = core.workspace().ok_or_else(refused)?;
        let registered_here = core.store.read(|store| {
            store
                .registration_for(&call.session.target)
                .is_some_and(|registration| {
                    registration.base_url == workspace.base_url
                        && registration
                            .workspace_key
                            .as_ref()
                            .is_none_or(|key| key == &workspace.key)
                })
        });
        if !registered_here {
            return Err(refused());
        }
        let peer = peer::verify(
            &SystemProcesses::default(),
            &SystemSignatures,
            &call.expected,
            call.peer.helper.0,
            agent_relay_node::relay::peer::current_uid(),
        )
        .map_err(|_| refused())?;
        if peer.incarnation() != call.peer {
            return Err(refused());
        }
        core.plugins
            .sessions
            .find_session(&call.session.target)
            .filter(|s| s.live)
            .ok_or_else(refused)
    }
}
