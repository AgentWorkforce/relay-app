//! Private authenticated session-socket route. No provider bearer or grant is
//! returned: only this Core's exact already-staged message for the current
//! full registration can become an ACP turn.
use super::{control, proof, runtime, session::Delivery, setup};
use crate::{account::Account, mcp_settings::Binding};
use agent_relay_node::relay::{
    daemon::Core,
    devin::{self, inbox, DevinConfig},
    outbound::{Outbound, OutboundError, Request},
    process::{ProcessTable, SystemProcesses},
    store::{Registration, SessionKind, Target},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
mod dispatch;
pub const ROUTE: &str = "/devin/acp";
#[derive(Clone)]
pub struct Active {
    receipt: inbox::Receipt,
    delivery_id: String,
    message_id: String,
    text: String,
}
pub type Registry = control::Registry<Registration, Active>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    binding: Binding,
    generation: String,
    op: String,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    child: Option<i32>,
    #[serde(default)]
    ticket: Option<String>,
    #[serde(default)]
    delivery_id: Option<String>,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
}
fn refused() -> OutboundError {
    OutboundError::new(409,"devin_wake_unavailable","This Devin conversation could not be verified for automatic wake-up. Reconnect the Relay-enabled conversation; do not repeat an uncertain message.")
}
pub fn which(request: &Request) -> bool {
    request.method == "POST" && request.path == ROUTE
}
fn process(p: agent_relay_node::relay::process::ProcessInfo) -> proof::Process {
    proof::Process {
        pid: p.pid,
        uid: p.uid,
        parent: p.parent,
        start: p.start,
    }
}
trait Host: Send + Sync {
    fn runtime(&self, home: &Path) -> Option<runtime::Runtime>;
    fn evidence(&self, config: &DevinConfig) -> Box<dyn proof::Evidence>;
    fn static_signed(&self, runtime: &runtime::Runtime) -> bool;
    fn dead(&self, process: &proof::Process) -> bool;
}
struct SystemHost;
impl Host for SystemHost {
    fn runtime(&self, home: &Path) -> Option<runtime::Runtime> {
        if !cfg!(target_os = "macos")
            || crate::executable_identity::StartedExecutable::current()
                .is_some_and(|e| e.replaced())
        {
            return None;
        }
        runtime::locate(home)
    }
    fn evidence(&self, config: &DevinConfig) -> Box<dyn proof::Evidence> {
        Box::new(Evidence {
            table: SystemProcesses::default(),
            config: config.clone(),
        })
    }
    fn static_signed(&self, runtime: &runtime::Runtime) -> bool {
        runtime.signed()
    }
    fn dead(&self, p: &proof::Process) -> bool {
        let table = SystemProcesses::default();
        table.process_gone(p.pid)
            || table.zombie(p.pid)
            || table
                .process(p.pid)
                .is_some_and(|now| now.uid != p.uid || now.start != p.start)
    }
}
struct Evidence {
    table: SystemProcesses,
    config: DevinConfig,
}
impl proof::Evidence for Evidence {
    fn process(&self, pid: i32) -> Option<proof::Process> {
        self.table
            .process(pid)
            .filter(|_| !self.table.zombie(pid))
            .map(process)
    }
    fn executable(&self, pid: i32) -> Option<PathBuf> {
        self.table.executable(pid)
    }
    fn arguments(&self, pid: i32) -> Vec<String> {
        self.table.arguments(pid)
    }
    fn trusted_relay_helper(&self, pid: i32, expected: &Path) -> bool {
        self.table.is_trusted_relay_helper(pid, expected)
    }
    fn signed_native(&self, pid: i32) -> bool {
        crate::code_signing::live_valid(pid, runtime::NATIVE_REQUIREMENT)
    }
    fn signed_runtime(&self, pid: i32) -> bool {
        crate::code_signing::live_valid(pid, runtime::CLI_REQUIREMENT)
    }
    fn holds_session(&self, pid: i32, sid: &str) -> bool {
        devin::held_session(&self.config, &self.table, pid).as_deref() == Some(sid)
    }
    fn same_file(&self, a: &Path, b: &Path) -> bool {
        same_file::is_same_file(a, b).unwrap_or(false)
    }
}
struct Current {
    choice: setup::Choice,
    runtime: runtime::Runtime,
    helper: PathBuf,
    arguments: Vec<String>,
    evidence: Box<dyn proof::Evidence>,
    config: DevinConfig,
    controller: proof::Process,
}
fn current(
    core: &Arc<Core>,
    account: &Account,
    envelope: &Envelope,
    host: &dyn Host,
) -> Result<Current, OutboundError> {
    if !crate::copilot_dispatch::binding_current(core, &envelope.binding) {
        return Err(refused());
    }
    let installer = account.mcp_config.get().ok_or_else(refused)?;
    if !installer.devin_connection_ready(&envelope.binding) {
        return Err(refused());
    }
    let choice = setup::load(&super::settings::state_path(core))
        .map_err(|_| refused())?
        .ok_or_else(refused)?;
    let scope = super::settings::scope(&envelope.binding);
    if choice.scope != scope || choice.generation != envelope.generation {
        return Err(refused());
    }
    let runtime = host.runtime(&core.config().home).ok_or_else(refused)?;
    let helper = installer.copilot_helper();
    let arguments = super::settings::arguments(
        core,
        &envelope.binding,
        &choice.generation,
        &runtime.executable,
    );
    let expected = setup::entry(&super::settings::entry_id(core), &helper, &arguments);
    // Names/descriptions may change, but executable and every authority-bearing
    // argument must still be exactly this installation's prepared entry.
    if choice.entry["id"] != expected["id"]
        || choice.entry["distribution"] != expected["distribution"]
    {
        return Err(refused());
    }
    let config = DevinConfig::from_env(
        &|key| core.config().env.get(key).cloned(),
        &core.config().home,
    );
    let evidence = host.evidence(&config);
    let controller = evidence
        .process(std::process::id() as i32)
        .ok_or_else(refused)?;
    Ok(Current {
        choice,
        runtime,
        helper,
        arguments,
        evidence,
        config,
        controller,
    })
}
fn verify(
    current: &Current,
    uid: u32,
    pid: i32,
    envelope: &Envelope,
) -> Result<proof::Verified, OutboundError> {
    let expected = proof::Expected {
        helper: &current.helper,
        arguments: &current.arguments,
        native: &current.runtime.native,
        runtime: &current.runtime.executable,
    };
    proof::verify(
        current.evidence.as_ref(),
        &expected,
        uid,
        pid,
        envelope.child.ok_or_else(refused)?,
        envelope.session.as_deref().ok_or_else(refused)?,
        current.controller.clone(),
    )
    .ok_or_else(refused)
}
fn registration(core: &Core, sid: &str) -> Result<Registration, OutboundError> {
    let target = Target::new(SessionKind::Devin, sid);
    let workspace = core.workspace().ok_or_else(refused)?;
    core.store
        .read(|store| store.registration_for(&target).cloned())
        .filter(|r| {
            r.base_url == workspace.base_url && r.workspace_key.as_ref() == Some(&workspace.key)
        })
        .ok_or_else(refused)
}
fn allowed(core: &Core, current: &Current) -> bool {
    current
        .choice
        .admits(&current.choice.scope, &current.choice.generation)
        && core
            .settings()
            .get(devin::SETTING)
            .is_none_or(|v| v == true)
    // pending_devin_for reapplies the shared per-message approval policy
    // after this check, rather than blocking every approved/admin message.
}
/// Runs only inside the public inbox's acquired journal/record lock. These
/// are current memory-only authority checks, plus the owned setup state read;
/// this function must never discover or reenter the inbox.
fn policy_current(
    core: &Core,
    account: &Account,
    envelope: &Envelope,
    bound: &control::Binding<Registration>,
    delivery: &str,
    message: &str,
    text: &str,
) -> bool {
    account.devin_dispatch.accepts()
        && crate::copilot_dispatch::binding_current(core, &envelope.binding)
        && core
            .settings()
            .get(devin::SETTING)
            .is_none_or(|v| v == true)
        && setup::load(&super::settings::state_path(core))
            .ok()
            .flatten()
            .is_some_and(|choice| {
                choice.admits(&bound.scope, &envelope.generation)
                    && bound.generation
                        == format!(
                            "{}-{}",
                            choice.generation,
                            core.plugins.cloud.identity_sync_generation()
                        )
            })
        && registration(core, &bound.registration.target.id).is_ok_and(|r| r == bound.registration)
        && core.devin_offer_allowed(&bound.registration, delivery, message, text)
}
fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn binding(
    core: &Core,
    envelope: &Envelope,
    current: &Current,
    peer: proof::Verified,
    registration: Registration,
) -> control::Binding<Registration> {
    control::Binding {
        scope: super::settings::scope(&envelope.binding),
        generation: format!(
            "{}-{}",
            current.choice.generation,
            core.plugins.cloud.identity_sync_generation()
        ),
        peer,
        registration,
        helper_image: current.helper.clone(),
        native_image: current.runtime.native.clone(),
        runtime_image: current.runtime.executable.clone(),
        arguments: current.arguments.clone(),
    }
}
fn consumer(
    current: &Current,
    b: &control::Binding<Registration>,
) -> Result<inbox::Consumer, control::Refused> {
    let p = |v: &proof::Process| {
        current
            .evidence
            .process(v.pid)
            .filter(|p| *p == *v)
            .map(|p| agent_relay_node::relay::process::ProcessInfo {
                pid: p.pid,
                uid: p.uid,
                parent: p.parent,
                start: p.start,
            })
            .ok_or(control::Refused::BindingChanged)
    };
    inbox::Consumer::acp(
        p(&b.peer.helper)?,
        p(&b.peer.controller)?,
        p(&b.peer.child)?,
        &b.generation,
    )
    .map_err(|_| control::Refused::BindingChanged)
}
pub async fn route(
    account: impl AsRef<Account> + Send + 'static,
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    request: &Request,
) -> Result<Value, OutboundError> {
    route_with(account, outbound, pid, uid, request, Arc::new(SystemHost)).await
}
// The OS-proof seam is private and supplied explicitly per call. Production
// always selects SystemHost; fixture authorities exist only in cfg(test).
async fn route_with(
    account: impl AsRef<Account> + Send + 'static,
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    request: &Request,
    host: Arc<dyn Host>,
) -> Result<Value, OutboundError> {
    if !which(request)
        || uid != agent_relay_node::relay::peer::current_uid()
        || request.body.len() > 8192
    {
        return Err(refused());
    }
    let envelope: Envelope = serde_json::from_slice(&request.body).map_err(|_| refused())?;
    let core = outbound.core.clone();
    // All kernel, signature and journal work is kept off the async executor.
    tokio::task::spawn_blocking(move || {
        run(account.as_ref(), &core, pid, uid, envelope, host.as_ref())
    })
    .await
    .map_err(|_| refused())?
}
fn retire_birth(core: &Core, account: &Account, uid: u32, pid: i32, start: u64) {
    let config = DevinConfig::from_env(
        &|key| core.config().env.get(key).cloned(),
        &core.config().home,
    );
    if let Ok(receipts) = account.devin_dispatch.retire(uid, pid, start) {
        for active in receipts {
            let _ = inbox::in_doubt(&config, &active.receipt);
        }
    }
}
fn prune_with(core: &Core, account: &Account, host: &dyn Host) {
    if let Ok(bindings) = account.devin_dispatch.bindings() {
        for b in bindings {
            if [&b.peer.helper, &b.peer.controller, &b.peer.child]
                .into_iter()
                .any(|p| host.dead(p))
            {
                let p = &b.peer.helper;
                retire_birth(core, account, p.uid, p.pid, p.start);
            }
        }
    }
}
fn prune(core: &Core, account: &Account) {
    prune_with(core, account, &SystemHost);
}

fn run(
    account: &Account,
    core: &Arc<Core>,
    pid: i32,
    uid: u32,
    envelope: Envelope,
    host: &dyn Host,
) -> Result<Value, OutboundError> {
    // A benign lost race or policy refusal does not discard another active
    // ticket's receipt authority. Only proven-dead process births are retired.
    dispatch::run_bound(account, core, pid, uid, envelope, host)
}

/// Off closes admission first and waits for positively reconciled grants.
/// Unreachable/live consumers do not become implicit cancellation acknowledgements.
pub fn drain_off(account: &Account, core: &Core, budget: Duration) -> Result<(), ()> {
    let deadline = Instant::now() + budget;
    while !account.devin_dispatch.off_confirmed() {
        prune(core, account);
        if Instant::now() >= deadline {
            return Err(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "api_tests.rs"]
mod tests;
