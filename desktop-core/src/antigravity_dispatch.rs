//! Antigravity's managed stdio MCP bridge. Its runtime supplies the active
//! conversation in request `_meta`; the bridge verifies its direct parent and
//! held chat before Core uses a provider grant that never enters MCP config.
use crate::account::Account;
use crate::copilot_dispatch::stdio::{binding_with, reply_as, serve_with};
use crate::copilot_dispatch::{
    binding_current, classified, forward, helper_outdated,
    peer::{mismatch, HELPER_OUTDATED},
    protocol::request_valid,
    ANTIGRAVITY_RESTART,
};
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
    classified(forward::error(id, -32602, REFUSED), class)
}

/// Whether process `pid` is the configured helper `command`, run with exactly
/// `expected`. One still running from before an update is refused as
/// [`HELPER_OUTDATED`], any other caller as `helper_unverified`.
fn helper_peer(
    table: &dyn ProcessTable,
    pid: i32,
    uid: u32,
    command: &Path,
    expected: &[String],
) -> Result<(), &'static str> {
    let Some(peer) = table.process(pid) else {
        return Err("helper_unverified");
    };
    if !table
        .executable(pid)
        .is_some_and(|actual| same_file::is_same_file(actual, command).unwrap_or(false))
        || table.arguments(pid).get(1..) != Some(expected)
    {
        if peer.uid != uid {
            return Err("helper_unverified");
        }
        return Err(mismatch(table, pid, SUBCOMMAND, "helper_unverified"));
    }
    Ok(())
}

/// The reply to a helper [`helper_peer`] refused: a helper left running by
/// an update is told to restart, with no class, as every helper version
/// passes that reply on unchanged.
fn helper_refusal(id: &Value, class: &'static str) -> Value {
    if class == HELPER_OUTDATED {
        // -32000 is used for all three clients on purpose, so old helpers pass it through.
        agent_relay_node::relay::diagnostics::write(format_args!(
            "[antigravity-mcp] refused: {class}"
        ));
        return helper_outdated(id, ANTIGRAVITY_RESTART);
    }
    refusal(id, class)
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
    // A tool shell can also be a direct runtime child on some platforms.
    // The open conversation database (not an idle presence lock) must name
    // this call's one active chat, even when the runtime hosts other chats.
    let attributable = proof::attributable(&config, table, runtime.pid, uid);
    if attributable.len() != 1 || attributable[0] != sid {
        return Err("conversation_unverified");
    }
    Ok(Some(sid))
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
    if let Err(class) = helper_peer(&table, pid, uid, &helper.command, &expected) {
        return Ok(helper_refusal(&id, class));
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
    use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};

    #[test]
    fn a_helper_left_running_by_an_update_is_told_to_restart_and_others_stay_unverified() {
        let root = tempfile::tempdir().unwrap();
        let command = root.path().join("agent-relay-probe");
        std::fs::write(&command, "synthetic helper").unwrap();
        let binding = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "w".into(),
            account_id: "a".into(),
        };
        let expected = arguments(&binding, false, None);
        let uid = agent_relay_node::relay::peer::current_uid();
        let table = FakeProcesses::default();
        let process = |executable: Option<std::path::PathBuf>, args: &[String]| FakeProcess {
            parent: 1,
            uid,
            start: 7,
            executable,
            arguments: std::iter::once("agent-relay-probe".to_string())
                .chain(args.iter().cloned())
                .collect(),
            ..Default::default()
        };
        let check = |pid| helper_peer(&table, pid, uid, &command, &expected);
        table.insert(1, process(Some(command.clone()), &expected));
        assert_eq!(check(1), Ok(()));
        let previous = root.path().join("previous");
        std::fs::write(&previous, "synthetic helper").unwrap();
        table.insert(2, process(Some(previous), &expected));
        table.insert(3, process(None, &expected));
        let socket = arguments(&binding, false, Some(Path::new("/profile/relay.sock")));
        table.insert(4, process(Some(command.clone()), &socket));
        for pid in [2, 3, 4] {
            assert_eq!(check(pid), Err(HELPER_OUTDATED), "{pid}");
        }
        table.insert(5, process(Some(command.clone()), &expected[1..]));
        let mut foreign = process(Some(command.clone()), &socket);
        foreign.uid = uid + 1;
        table.insert(6, foreign);
        for pid in [5, 6, 7] {
            assert_eq!(check(pid), Err("helper_unverified"), "{pid}");
        }

        let id = json!(9);
        let reply = helper_refusal(&id, HELPER_OUTDATED);
        assert_eq!(reply, helper_outdated(&id, ANTIGRAVITY_RESTART));
        assert!(reply["error"].get("data").is_none(), "{reply}");
        let text = reply["error"]["message"].as_str().unwrap();
        assert!(
            text.starts_with("This chat's Agent Relay MCP server is not the one"),
            "{text}"
        );
        assert!(text.contains("(in Antigravity: "), "{text}");
        let other = helper_refusal(&id, "helper_unverified");
        assert_eq!(other["error"]["message"], REFUSED);
        assert!(other["error"]["data"]["class"].is_string());
        // The helper Antigravity is running now passes the reply through.
        let body = json!({"ok": true, "data": reply}).to_string().into_bytes();
        assert_eq!(
            reply_as::<()>(&id, Ok((200, body)), &|_| REFUSED.to_owned()),
            reply
        );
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
