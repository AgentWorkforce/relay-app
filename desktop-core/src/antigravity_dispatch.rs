//! Antigravity's managed stdio MCP bridge. Its runtime supplies the active
//! conversation in request `_meta`; the bridge verifies its direct parent and
//! held chat before Core uses a provider grant that never enters MCP config.
use crate::account::Account;
use crate::copilot_dispatch::stdio::{binding_with, reply_as, serve_with};
use crate::copilot_dispatch::{binding_current, classified, forward, protocol::request_valid};
use crate::desktop_identity::Identities;
use crate::mcp_settings::Binding;
use agent_relay_node::relay::{
    antigravity::{proof, AntigravityConfig},
    cli::{session_hook_socket, socket_response},
    daemon::Core,
    outbound::{Outbound, OutboundError, Request},
    process::{ProcessTable, SystemProcesses},
    store::{SessionKind, Target},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub const SUBCOMMAND: &str = "antigravity-mcp";
const ROUTE: &str = "/copilot/mcp?antigravity=mcp";
const BUDGET: Duration = Duration::from_secs(60);
const LOCAL_BUDGET: Duration = Duration::from_secs(75);
const REFUSED: &str = "Agent Relay could not verify this Antigravity chat. Repair Antigravity in Agent Relay Providers, then retry.";
const MULTI_CHAT_UNAVAILABLE: &str =
    "Agent Relay tools in Antigravity need one open chat on this platform.";
const UNKNOWN: &str = "The MCP outcome is unknown. Do not repeat an ambiguous send.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    binding: Binding,
    request: Value,
}

pub(crate) fn which(request: &Request) -> bool {
    request.method == "POST"
        && request.path == "/copilot/mcp"
        && request
            .query
            .iter()
            .any(|(key, value)| key == "antigravity" && value == "mcp")
}

pub(crate) fn arguments(
    binding: &Binding,
    development: bool,
    socket: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        SUBCOMMAND.into(),
        "--site".into(),
        binding.site_url.clone(),
        "--workspace".into(),
        binding.workspace_id.clone(),
        "--account".into(),
        binding.account_id.clone(),
    ];
    if let Some(socket) = socket {
        args.extend(["--socket".into(), socket.to_string_lossy().into_owned()]);
    }
    if development {
        args.push("--dev".into());
    }
    args
}

pub fn main(args: &[String]) -> i32 {
    if args == ["--help"] || args == ["-h"] {
        println!("antigravity-mcp --site <origin> --workspace <id> --account <id> [--socket <path>] [--dev]");
        return 0;
    }
    let Some((binding, development, named)) = binding_with(args, true) else {
        eprintln!("Invalid Antigravity MCP configuration.");
        return 2;
    };
    if named.as_deref().is_some_and(|path| !path.is_absolute()) {
        return 2;
    }
    let build = crate::relay_build::hook_build(development);
    let Some(socket) = session_hook_socket(named.as_deref(), &build) else {
        return 2;
    };
    let dispatch = Arc::new(move |request: &Value| {
        let body =
            serde_json::to_vec(&json!({"binding":binding,"request":request})).unwrap_or_default();
        reply_as(
            &request["id"],
            socket_response(&socket, "POST", ROUTE, &body, LOCAL_BUDGET),
            &|_| REFUSED.to_owned(),
        )
    });
    match serve_with(std::io::stdin().lock(), std::io::stdout(), dispatch, true) {
        Ok(()) => 0,
        Err(()) => 2,
    }
}

fn refusal(id: &Value, class: &'static str) -> Value {
    agent_relay_node::relay::diagnostics::write(format_args!("[antigravity-mcp] refused: {class}"));
    let message = if class == "multichat_unavailable" {
        MULTI_CHAT_UNAVAILABLE
    } else {
        REFUSED
    };
    classified(forward::error(id, -32602, message), class)
}

/// Keep the MCP connection discoverable while Cloud rolls out native chat
/// identity. Calls that can act on a chat still require that capability.
fn discovery_request(request: &Value) -> bool {
    matches!(
        request["method"].as_str(),
        Some("initialize" | "notifications/initialized" | "ping" | "tools/list")
    )
}

/// A trusted Google runtime directly launched this configured helper, and
/// currently holds the chat whose ID it attached to this call's MCP metadata.
fn caller_chat(
    core: &Core,
    pid: i32,
    uid: u32,
    request: &Value,
    table: &dyn ProcessTable,
) -> Result<Option<String>, &'static str> {
    let helper = table
        .process(pid)
        .filter(|process| process.uid == uid)
        .ok_or("caller_unverified")?;
    let runtime = proof::host(table, helper.parent, uid)
        .ok_or("runtime_unverified")?
        .0;
    if table.process(pid) != Some(helper) {
        return Err("caller_changed");
    }
    if request["method"] != "tools/call" {
        return Ok(None);
    }
    let sid = request["params"]["_meta"]["antigravity.google/conversation_id"]
        .as_str()
        .filter(|id| Target::new(SessionKind::Antigravity, *id).is_valid())
        .ok_or("conversation_missing")?
        .to_ascii_lowercase();
    let config = AntigravityConfig::from_env(&|_| None, &core.config.home);
    // A tool shell can also be a direct runtime child, and the runtime may
    // briefly close another chat's database while its shell still runs.
    // Request metadata alone is therefore never proof of the caller chat.
    // On macOS the helper's stdin and stdout pipes must terminate in the
    // trusted runtime. Antigravity's run_command shells use a PTY, while the
    // runtime starts its managed MCP helper with a dedicated pipe pair.
    let attributable = proof::attributable(&config, table, runtime.pid, uid);
    if !attributable.iter().any(|candidate| candidate == &sid) {
        return Err("conversation_unverified");
    }
    if cfg!(target_os = "macos") {
        if !mcp_stdio_owned_by_runtime(pid, runtime.pid) {
            return Err("conversation_unverified");
        }
    } else if attributable.len() != 1 {
        return Err("multichat_unavailable");
    }
    if table.process(pid) != Some(helper)
        || proof::host(table, runtime.pid, uid).map(|(host, _)| host) != Some(runtime)
    {
        return Err("conversation_unverified");
    }
    Ok(Some(sid))
}

/// The two ends of each MCP stdio pipe must be held by the verified runtime
/// and its helper. A tool subprocess cannot acquire the runtime's peer ends.
#[cfg(target_os = "macos")]
fn mcp_stdio_owned_by_runtime(helper: i32, runtime: i32) -> bool {
    use std::mem::{size_of, zeroed};

    // macOS sys/proc_info.h: pipe_fdinfo is 184 bytes on both supported
    // architectures; pipe_handle and pipe_peerhandle begin at 160 and 168.
    const PIPE_INFO: i32 = 6;
    fn pipe(pid: i32, fd: i32) -> Option<(u64, u64)> {
        let mut bytes = [0u8; 184];
        let read = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd,
                PIPE_INFO,
                bytes.as_mut_ptr().cast(),
                bytes.len() as i32,
            )
        };
        if read != bytes.len() as i32 {
            return None;
        }
        let handle = u64::from_ne_bytes(bytes[160..168].try_into().ok()?);
        let peer = u64::from_ne_bytes(bytes[168..176].try_into().ok()?);
        (handle != 0 && peer != 0).then_some((handle, peer))
    }
    let Some(input) = pipe(helper, 0) else {
        return false;
    };
    let Some(output) = pipe(helper, 1) else {
        return false;
    };
    if input == output || input.0 == output.0 || input.1 == output.1 {
        return false;
    }
    let bytes =
        unsafe { libc::proc_pidinfo(runtime, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return false;
    }
    let count = bytes as usize / size_of::<libc::proc_fdinfo>() + 16;
    let mut descriptors: Vec<libc::proc_fdinfo> = (0..count).map(|_| unsafe { zeroed() }).collect();
    let read = unsafe {
        libc::proc_pidinfo(
            runtime,
            libc::PROC_PIDLISTFDS,
            0,
            descriptors.as_mut_ptr().cast(),
            (count * size_of::<libc::proc_fdinfo>()) as i32,
        )
    };
    if read <= 0 || read as usize % size_of::<libc::proc_fdinfo>() != 0 {
        return false;
    }
    descriptors.truncate(read as usize / size_of::<libc::proc_fdinfo>());
    let mut input_peer = false;
    let mut output_peer = false;
    for descriptor in descriptors {
        if descriptor.proc_fdtype != libc::PROX_FDTYPE_PIPE as u32 {
            continue;
        }
        let Some((handle, peer)) = pipe(runtime, descriptor.proc_fd) else {
            continue;
        };
        input_peer |= (handle, peer) == (input.1, input.0);
        output_peer |= (handle, peer) == (output.1, output.0);
    }
    input_peer && output_peer
}

#[cfg(not(target_os = "macos"))]
fn mcp_stdio_owned_by_runtime(_helper: i32, _runtime: i32) -> bool {
    false
}

pub(crate) async fn route(
    account: Arc<Account>,
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    request: &Request,
) -> Result<Value, OutboundError> {
    let fail = |class| OutboundError::new(409, class, REFUSED);
    if uid != agent_relay_node::relay::peer::current_uid() || request.body.len() > 1 << 20 {
        return Err(fail("caller_unverified"));
    }
    let envelope: Envelope =
        serde_json::from_slice(&request.body).map_err(|_| fail("request_invalid"))?;
    if !request_valid(&envelope.request) || !binding_current(&outbound.core, &envelope.binding) {
        return Err(fail("request_invalid"));
    }
    let id = envelope.request["id"].clone();
    let Some(installer) = account.mcp_config.get().cloned() else {
        return Ok(refusal(&id, "provider_unconfigured"));
    };
    let Some(hosted) = installer.antigravity_dispatch_hosted(Some(&envelope.binding)) else {
        return Ok(refusal(&id, "provider_unconfigured"));
    };
    if !discovery_request(&envelope.request)
        && !Identities::new(outbound.core.clone()).antigravity_identity_verified()
    {
        return Ok(refusal(&id, "cloud_capability_unavailable"));
    }
    let expected = arguments(
        &envelope.binding,
        installer.cursor_development(),
        installer.cursor_session_socket().as_deref(),
    );
    let Some(helper) = hosted.antigravity_stdio.as_ref() else {
        return Ok(refusal(&id, "helper_unverified"));
    };
    let table = SystemProcesses::default();
    let peer = table.process(pid);
    if !table
        .executable(pid)
        .is_some_and(|actual| same_file::is_same_file(actual, &helper.command).unwrap_or(false))
        || table.arguments(pid).get(1..) != Some(expected.as_slice())
        || peer.is_none()
    {
        return Ok(refusal(&id, "helper_unverified"));
    }
    let sid = match caller_chat(&outbound.core, pid, uid, &envelope.request, &table) {
        Ok(sid) => sid,
        Err(class) => return Ok(refusal(&id, class)),
    };
    let generation = outbound.core.plugins.cloud.identity_sync_generation();
    if envelope.request["params"]["name"] == "join_relay" {
        let Some(sid) = sid.as_deref() else {
            return Ok(refusal(&id, "conversation_missing"));
        };
        let target = Target::new(SessionKind::Antigravity, sid);
        if outbound
            .core
            .register_target(&target, None, None)
            .await
            .is_err()
        {
            return Ok(refusal(&id, "registration_failed"));
        }
        Identities::new(outbound.core.clone())
            .sync_desktop_identities()
            .await;
    }
    if !binding_current(&outbound.core, &envelope.binding)
        || outbound.core.plugins.cloud.identity_sync_generation() != generation
    {
        return Ok(refusal(&id, "account_changed"));
    }
    let bearer = hosted
        .headers
        .get("Authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| fail("provider_unconfigured"))?
        .to_owned();
    let binding = envelope.binding;
    let body = envelope.request;
    let response = tokio::task::spawn_blocking(move || {
        forward::post_for(
            forward::Client::Antigravity,
            &binding,
            &bearer,
            &body,
            Instant::now() + BUDGET,
        )
    })
    .await;
    Ok(match response {
        Ok(Ok(reply)) => reply,
        Ok(Err(class)) => refusal(&id, class),
        Err(_) => classified(forward::error(&id, -32000, UNKNOWN), "outcome_unknown"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn multi_chat_mcp_requires_stdio_pipes_held_by_parent() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(mcp_stdio_owned_by_runtime(
            child.id() as i32,
            std::process::id() as i32,
        ));
        drop(child.stdin.take());
        child.wait().unwrap();

        let mut tool = Command::new("/bin/cat")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(!mcp_stdio_owned_by_runtime(
            tool.id() as i32,
            std::process::id() as i32,
        ));
        tool.wait().unwrap();
        assert!(!mcp_stdio_owned_by_runtime(
            std::process::id() as i32,
            std::process::id() as i32,
        ));
    }

    #[test]
    fn discovery_stays_available_without_native_identity() {
        for method in [
            "initialize",
            "notifications/initialized",
            "ping",
            "tools/list",
        ] {
            assert!(discovery_request(&json!({"method": method})), "{method}");
        }
        for method in [
            "tools/call",
            "resources/list",
            "resources/read",
            "resources/templates/list",
            "prompts/list",
            "prompts/get",
        ] {
            assert!(!discovery_request(&json!({"method": method})), "{method}");
        }
    }
}
