//! Core's two OpenCode routes on the peer-authenticated session socket: the
//! plugin's ticket request ([`ticket`]) and the helper's MCP request
//! ([`route`]). The grant stays in Core.
use super::tickets::{self, Ticket, Tickets};
use super::META;
use crate::account::Account;
use crate::claude_attestation::FIELD;
use crate::copilot_dispatch::{
    binding_current, classified, forward, protocol::request_valid,
    protocol::transport_capabilities, refusal_class,
};
use crate::cursor_dispatch::proof::canonical;
use crate::desktop_identity::Identities;
use crate::mcp_settings::Binding;
use agent_relay_node::relay::{
    outbound::{Outbound, OutboundError, Request},
    process::{ProcessInfo, ProcessTable, SystemProcesses},
    store::{SessionKind, Target},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long Core spends on one helper request, the hosted reply included.
pub(super) const DISPATCH_BUDGET: Duration = Duration::from_secs(60);
/// How long the helper waits for Core's answer.
pub(super) const LOCAL_RESPONSE_BUDGET: Duration = Duration::from_secs(75);
const _: () = assert!(LOCAL_RESPONSE_BUDGET.as_millis() > DISPATCH_BUDGET.as_millis());
/// How long the ticket command waits for Core's answer.
pub(super) const TICKET_BUDGET: Duration = Duration::from_secs(15);
/// The largest canonical arguments a ticket binds.
const MAX_ARGS: usize = 64 << 10;

const REFUSED: &str = "Agent Relay could not verify this OpenCode call.";
const UNKNOWN: &str = "The MCP outcome is unknown. Do not repeat an ambiguous send.";

/// The class only, never call data; to stderr and the core's `core.log`.
fn log_refusal(class: &str) {
    agent_relay_node::relay::diagnostics::write(format_args!(
        "[opencode-dispatch] refused a call: {}",
        refusal_class(class)
    ));
}

fn refused(class: &'static str) -> OutboundError {
    log_refusal(class);
    OutboundError::new(409, refusal_class(class), REFUSED)
}

/// A refusal of request `id`, carrying only its class.
fn refusal(id: &Value, class: &'static str) -> Value {
    log_refusal(class);
    classified(forward::error(id, -32000, REFUSED), class)
}

/// Whether the kernel's executable for `pid` is OpenCode: `opencode`, or
/// the `opencode.exe` the npm package installs and execs.
fn is_opencode(table: &dyn ProcessTable, pid: i32) -> bool {
    table.executable(pid).is_some_and(|executable| {
        executable
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "opencode" || name == "opencode.exe")
    })
}

/// Whether `pid` is this build's probe, run with exactly `expected`.
fn runs(table: &dyn ProcessTable, pid: i32, probe: &Path, expected: &[String]) -> bool {
    table
        .executable(pid)
        .is_some_and(|actual| same_file::is_same_file(actual, probe).unwrap_or(false))
        && table.arguments(pid).get(1..) == Some(expected)
}

/// The OpenCode process directly above `process`, this user's.
fn holder(table: &dyn ProcessTable, process: &ProcessInfo, uid: u32) -> Option<ProcessInfo> {
    table
        .process(process.parent)
        .filter(|parent| parent.uid == uid && is_opencode(table, parent.pid))
}

/// A call's arguments without any ticket field, the ticket field, and the
/// arguments' canonical form.
type Split = (Map<String, Value>, Option<Value>, String);

/// `args` split as [`Split`] says.
fn arguments(args: &Value) -> Result<Split, &'static str> {
    let mut args = match args {
        Value::Object(map) => map.clone(),
        Value::Null => Map::new(),
        _ => return Err("opencode_call_invalid"),
    };
    let ticket = args.remove(FIELD);
    let text = canonical(&Value::Object(args.clone()));
    if text.len() > MAX_ARGS {
        return Err("opencode_call_invalid");
    }
    Ok((args, ticket, text))
}

/// A hosted MCP tool's own name, as Agent Relay's tools are named.
fn valid_tool(tool: &str) -> bool {
    (1..=128).contains(&tool.len())
        && tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketRequest {
    binding: Binding,
    session: String,
    tool: String,
    #[serde(default)]
    args: Value,
}

/// Every check on a ticket request from process `pid`: this build's ticket
/// command run as the plugin names it, directly under an OpenCode process
/// of this user's, for which the relay's own caller attribution (`caller`)
/// names exactly `session`. Returns that OpenCode process and the session.
pub(super) fn attributed(
    table: &dyn ProcessTable,
    uid: u32,
    pid: i32,
    probe: &Path,
    expected: &[String],
    session: &str,
    caller: &dyn Fn(i32) -> Option<Target>,
) -> Result<(ProcessInfo, Target), &'static str> {
    let process = table
        .process(pid)
        .filter(|p| p.uid == uid)
        .ok_or("caller_unverified")?;
    if !runs(table, pid, probe, expected) {
        return Err("opencode_helper_unverified");
    }
    let holder = holder(table, &process, uid).ok_or("opencode_chat_unverified")?;
    let target = caller(pid)
        .filter(|t| matches!(t.kind, SessionKind::OpenCode | SessionKind::OpenCodeOpen))
        .filter(|t| t.id == session)
        .ok_or("opencode_chat_unverified")?;
    // Still the same processes once the session was attributed.
    if table.process(pid) != Some(process) || table.process(holder.pid) != Some(holder) {
        return Err("opencode_chat_unverified");
    }
    Ok((holder, target))
}

/// [`super::TICKET_ROUTE`]: the plugin's ticket command asks for a ticket
/// for one call of `tool` with `args` in OpenCode session `session`.
pub(crate) async fn ticket(
    account: Arc<Account>,
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    request: &Request,
) -> Result<Value, OutboundError> {
    if uid != agent_relay_node::relay::peer::current_uid() {
        return Err(refused("caller_unverified"));
    }
    if request.body.len() > 256 << 10 {
        return Err(refused("request_invalid"));
    }
    let input: TicketRequest =
        serde_json::from_slice(&request.body).map_err(|_| refused("request_invalid"))?;
    if !agent_relay_node::relay::opencode::is_session_id(&input.session) || !valid_tool(&input.tool)
    {
        return Err(refused("opencode_call_invalid"));
    }
    if !binding_current(&outbound.core, &input.binding) {
        return Err(refused("binding_mismatch"));
    }
    let installer = account
        .mcp_config
        .get()
        .cloned()
        .ok_or_else(|| refused("provider_unconfigured"))?;
    let transport = installer
        .opencode_dispatch_hosted(Some(&input.binding))
        .and_then(|hosted| hosted.opencode_stdio)
        .ok_or_else(|| refused("opencode_transport_unavailable"))?;
    let (_, _, text) = arguments(&input.args).map_err(refused)?;
    let core = outbound.core.clone();
    let generation = core.plugins.cloud.identity_sync_generation();
    let expected = super::ticket_arguments(&transport.args);
    let (session, sessions) = (input.session.clone(), core.plugins.sessions.clone());
    let (holder, target) = tokio::task::spawn_blocking(move || {
        attributed(
            &SystemProcesses::default(),
            uid,
            pid,
            &transport.command,
            &expected,
            &session,
            &|pid| sessions.caller(pid).ok().map(|found| found.target),
        )
    })
    .await
    .unwrap_or(Err("opencode_chat_unverified"))
    .map_err(refused)?;
    if core.plugins.cloud.identity_sync_generation() != generation {
        return Err(refused("account_changed"));
    }
    let id = account
        .copilot_dispatch
        .opencode_tickets
        .issue(
            Ticket {
                holder,
                target,
                tool: input.tool,
                args: tickets::digest(&text),
                generation,
            },
            Instant::now(),
        )
        .map_err(refused)?;
    Ok(json!({ "ticket": id }))
}

/// Takes any ticket out of a `tools/call` from a helper whose OpenCode
/// process is `holder`, drops any [`META`] the helper sent, and for a
/// ticket Core issued for exactly this call from under `holder`, sets
/// [`META`] to its session. A call without a ticket goes out as it is,
/// without [`META`]; a ticket that does not match is refused.
pub(super) fn redeem(
    request: &mut Value,
    holder: &ProcessInfo,
    tickets: &Tickets,
    generation: u64,
    now: Instant,
) -> Result<Option<Target>, &'static str> {
    if request["method"] != "tools/call" {
        return Ok(None);
    }
    let params = request
        .get_mut("params")
        .and_then(Value::as_object_mut)
        .ok_or("request_invalid")?;
    let tool = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or("request_invalid")?
        .to_owned();
    let (args, ticket, text) = arguments(params.get("arguments").unwrap_or(&Value::Null))?;
    params.insert("arguments".into(), Value::Object(args));
    match params.get_mut("_meta") {
        None => {}
        Some(Value::Object(meta)) => {
            meta.remove(META);
        }
        Some(_) => return Err("request_invalid"),
    }
    let Some(ticket) = ticket else {
        return Ok(None);
    };
    let id = ticket
        .as_str()
        .filter(|id| tickets::well_formed(id))
        .ok_or("opencode_ticket_invalid")?;
    let issued = tickets.take(id, now).ok_or("opencode_ticket_invalid")?;
    if issued.holder != *holder
        || issued.tool != tool
        || issued.args != tickets::digest(&text)
        || issued.generation != generation
    {
        return Err("opencode_ticket_invalid");
    }
    let meta = params
        .entry("_meta")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("request_invalid")?;
    meta.insert(META.into(), json!(issued.target.id));
    Ok(Some(issued.target))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    binding: Binding,
    request: Value,
}

/// The helper `pid`'s OpenCode process, when `pid` is this build's helper
/// run as OpenCode's entry names it, directly under OpenCode.
pub(super) fn helper_holder(
    table: &dyn ProcessTable,
    uid: u32,
    pid: i32,
    probe: &Path,
    expected: &[String],
) -> Option<ProcessInfo> {
    let process = table.process(pid).filter(|p| p.uid == uid)?;
    if !runs(table, pid, probe, expected) {
        return None;
    }
    let holder = holder(table, &process, uid)?;
    (table.process(pid) == Some(process)).then_some(holder)
}

/// [`super::ROUTE`]: one MCP request from the `opencode-mcp` helper.
pub(crate) async fn route(
    account: Arc<Account>,
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    request: &Request,
) -> Result<Value, OutboundError> {
    let deadline = Instant::now() + DISPATCH_BUDGET;
    if uid != agent_relay_node::relay::peer::current_uid() {
        return Err(refused("caller_unverified"));
    }
    if request.body.len() > 1 << 20 {
        return Err(refused("request_invalid"));
    }
    let envelope: Envelope =
        serde_json::from_slice(&request.body).map_err(|_| refused("request_invalid"))?;
    if !request_valid(&envelope.request) {
        return Err(refused("request_invalid"));
    }
    if !binding_current(&outbound.core, &envelope.binding) {
        return Err(refused("binding_mismatch"));
    }
    let id = envelope.request["id"].clone();
    let method = envelope.request["method"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(installer) = account.mcp_config.get().cloned() else {
        return Ok(refusal(&id, "provider_unconfigured"));
    };
    let Some(hosted) = installer.opencode_dispatch_hosted(Some(&envelope.binding)) else {
        return Ok(refusal(&id, "provider_unconfigured"));
    };
    let Some(transport) = hosted.opencode_stdio.clone() else {
        return Ok(refusal(&id, "provider_changed"));
    };
    let Some(bearer) = hosted
        .headers
        .get("Authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::to_owned)
    else {
        return Ok(refusal(&id, "provider_unconfigured"));
    };
    let core = outbound.core.clone();
    let generation = core.plugins.cloud.identity_sync_generation();
    let mut body = envelope.request;
    let redeemed = {
        let account = account.clone();
        tokio::task::spawn_blocking(move || {
            let table = SystemProcesses::default();
            let holder = helper_holder(&table, uid, pid, &transport.command, &transport.args)
                .ok_or("opencode_helper_unverified")?;
            let target = redeem(
                &mut body,
                &holder,
                &account.copilot_dispatch.opencode_tickets,
                generation,
                Instant::now(),
            )?;
            Ok::<_, &'static str>((body, target))
        })
        .await
        .unwrap_or(Err("opencode_helper_unverified"))
    };
    let (body, target) = match redeemed {
        Ok(redeemed) => redeemed,
        Err(class) => return Ok(refusal(&id, class)),
    };
    // The hosted server speaks the initialize-based protocol through this
    // bridge; answer the modern discovery probe as unsupported.
    if method == "server/discover" {
        return Ok(forward::error(
            &id,
            -32601,
            "Use initialize to negotiate this MCP connection.",
        ));
    }
    // A chat not on the relay yet joins as itself: put it on the relay and
    // sync its identity before Cloud looks it up.
    if let Some(target) = target.filter(|_| body["params"]["name"] == "join_relay") {
        if core.register_target(&target, None, None).await.is_err() {
            return Ok(refusal(&id, "opencode_chat_unverified"));
        }
        Identities::new(core.clone())
            .sync_desktop_identities()
            .await;
    }
    if !binding_current(&core, &envelope.binding)
        || core.plugins.cloud.identity_sync_generation() != generation
    {
        return Ok(refusal(&id, "account_changed"));
    }
    let binding = envelope.binding;
    let reply = tokio::task::spawn_blocking(move || {
        forward::post_for(
            forward::Client::OpenCode,
            &binding,
            &bearer,
            &body,
            deadline,
        )
    })
    .await;
    let mut reply = match reply {
        Ok(Ok(reply)) => reply,
        Ok(Err(class)) => classified(forward::error(&id, -32000, UNKNOWN), class),
        Err(_) => classified(forward::error(&id, -32000, UNKNOWN), "outcome_unknown"),
    };
    if reply.is_object() {
        reply["id"] = id;
    }
    if method == "initialize" {
        transport_capabilities(&mut reply);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests;
