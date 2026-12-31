//! The queued native call stays in Core until its provider witness exists.
use super::{
    authority::RegistrationIdentity,
    completion::Journal,
    evidence::Expected,
    peer::{self, Expected as PeerExpected, SystemSignatures},
    provider::{self, Login, ProviderAccount, Reader, Witnessed},
    registry::{QueueGate, Registry, Scope, Taken},
    transport::{Host, Pending, Transport, STATUS_TOOL, TOOL},
};
use agent_relay_node::relay::{
    daemon::Core,
    outbound::{Outbound, OutboundError, Request, VerifiedNativeSend},
    process::SystemProcesses,
    sessions::DiscoveredSession,
    store::{SessionKind, Target},
};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(30);
// Leave serialization/socket delivery margin inside the helper's 15s deadline.
const QUEUE_BUDGET: Duration = Duration::from_secs(12);
const MAX_CANDIDATES: usize = 16;

#[derive(Default)]
pub(crate) struct Manager(OnceLock<tokio::sync::watch::Receiver<Option<Arc<Runtime>>>>);

#[derive(Clone)]
struct Candidate {
    target: Target,
    identity: RegistrationIdentity,
}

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
    candidates: Mutex<HashMap<u64, Vec<Candidate>>>,
    journal: Option<Arc<Journal>>,
    workers: Arc<tokio::sync::Semaphore>,
    control_workers: Arc<tokio::sync::Semaphore>,
    operations: Arc<tokio::sync::Semaphore>,
    handle: tokio::runtime::Handle,
}

struct CandidateLease {
    runtime: Arc<Runtime>,
    reservation: u64,
}

impl Drop for CandidateLease {
    fn drop(&mut self) {
        if let Ok(mut candidates) = self.runtime.candidates.lock() {
            candidates.remove(&self.reservation);
        }
    }
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

/// Only bounded in-memory registration work runs under the store mutex.
fn candidates(core: &Core) -> Vec<Candidate> {
    core.store.read(|store| {
        store
            .registrations
            .iter()
            .filter(|r| {
                r.target.kind == SessionKind::ClaudeCloud && provider::session_valid(&r.target.id)
            })
            .take(MAX_CANDIDATES + 1)
            .filter_map(|registration| {
                let (owner, token) = store.credential_named(&registration.name)?;
                Some(Candidate {
                    target: registration.target.clone(),
                    identity: RegistrationIdentity::capture(&owner, &token),
                })
            })
            .collect()
    })
}

fn registration_current(core: &Core, candidate: &Candidate) -> bool {
    let Some(workspace) = core.workspace() else {
        return false;
    };
    core.store.read(|store| {
        let Some(registration) = store.registration_for(&candidate.target) else {
            return false;
        };
        if registration.base_url != workspace.base_url
            || registration
                .workspace_key
                .as_ref()
                .is_some_and(|key| key != &workspace.key)
        {
            return false;
        }
        store
            .credential_named(&registration.name)
            .is_some_and(|(live, token)| {
                live.target == candidate.target && candidate.identity.matches(&live, &token)
            })
    })
}

struct NativeHost(Weak<Runtime>);

fn refused() -> OutboundError {
    OutboundError::new(409, "claude_chat_native_unavailable",
        "Agent Relay could not verify this native Chat call. No new send was dispatched. Do not repeat an ambiguous send.")
}

fn refused_at(stage: diagnostic::Stage) -> OutboundError {
    diagnostic::log(stage);
    refused()
}

fn shared(core: &Core) -> bool {
    agent_relay_node::relay::claude_dirs::cloud_sessions_shared(
        &|key| core.config.env.get(key).cloned(),
        &core.config.home,
    )
}

fn reader(core: &Arc<Core>) -> Reader {
    let core = Arc::downgrade(core);
    Reader::consented(move || core.upgrade().is_some_and(|core| shared(&core)))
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
    Reader::consented(move || {
        let now = Instant::now();
        now < deadline
            && peer_live(&peer)
            && core.upgrade().is_some_and(|core| {
                scope(&core, &provider).is_some_and(|current| {
                    let now = Instant::now();
                    now < deadline && taken.is_current(&current, now)
                })
            })
    })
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

#[derive(Clone)]
struct Proof(Arc<VerifiedCall>);

struct VerifiedCall {
    taken: Arc<Taken>,
    provider: ProviderAccount,
    expected: PeerExpected,
    binding: crate::mcp_settings::Binding,
    session: DiscoveredSession,
    candidate: Candidate,
    key: String,
    peer: peer::Incarnation,
}

impl Proof {
    fn completion_session(&self, core: &Core) -> Result<DiscoveredSession, OutboundError> {
        self.current(core, true)
    }

    fn current(&self, core: &Core, completion: bool) -> Result<DiscoveredSession, OutboundError> {
        let call = &self.0;
        let fence = || {
            let current = scope(core, &call.provider)?;
            if !crate::copilot_dispatch::binding_current(core, &call.binding)
                || !registration_current(core, &call.candidate)
                || !peer_live(&call.peer)
            {
                return None;
            }
            let current_call = if completion {
                call.taken.completion_is_current(&current, Instant::now())
            } else {
                call.taken.is_current(&current, Instant::now())
            };
            current_call.then_some(())
        };
        fence().ok_or_else(refused)?;
        let current_expected = expected(core, &call.binding).ok_or_else(refused)?;
        if current_expected.helper != call.expected.helper
            || current_expected.arguments != call.expected.arguments
        {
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
        let session = core
            .plugins
            .sessions
            .find_session(&call.session.target)
            .filter(|s| s.live)
            .ok_or_else(refused)?;
        // Discovery may block: do not carry an earlier authorization across it.
        fence().ok_or_else(refused)?;
        Ok(session)
    }
}

impl VerifiedNativeSend for Proof {
    fn current_session(
        &self,
        core: &Core,
        request: &Map<String, Value>,
        key: &str,
    ) -> Result<DiscoveredSession, OutboundError> {
        if key != self.0.key || self.0.taken.call.arguments != Value::Object(request.clone()) {
            return Err(refused());
        }
        self.current(core, false)
    }
}

#[cfg(test)]
#[path = "dispatch/orchestration_tests.rs"]
mod orchestration_tests;

mod diagnostic;
mod host;
mod route;
mod worker;
