//! The two commands OpenCode runs: the `opencode-mcp` helper, the Copilot
//! helper's stdio framing with JSON-RPC batches refused, handing every
//! request to Core's [`super::ROUTE`]; and `opencode-mcp-ticket`, which the
//! plugin runs for one call's ticket. No token crosses either process.
use super::route::{LOCAL_RESPONSE_BUDGET, TICKET_BUDGET};
use crate::copilot_dispatch::stdio::{binding_with, reply_as, serve_with};
use agent_relay_node::relay::cli::{session_hook_socket, socket_response};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

/// What a refusal of class `class` tells the chat.
pub(super) fn message(class: &str) -> String {
    match class {
        "opencode_ticket_invalid" => "Agent Relay could not tie this call to the OpenCode chat \
             that made it, so it was not sent. Retry the call once."
            .to_owned(),
        "opencode_helper_unverified"
        | "opencode_transport_unavailable"
        | "provider_unconfigured"
        | "provider_changed" => "Agent Relay's OpenCode connection does not match this build. \
             Repair OpenCode in Agent Relay's Providers settings, then restart OpenCode."
            .to_owned(),
        "opencode_chat_unverified" => "Agent Relay could not confirm this OpenCode chat on the \
             relay. Do not repeat an ambiguous send."
            .to_owned(),
        _ => "Agent Relay could not complete this OpenCode call. Do not repeat an ambiguous send."
            .to_owned(),
    }
}

/// `reply` with a Desktop refusal's message replaced by what its class tells
/// the chat, naming the class.
fn with_class(mut reply: Value) -> Value {
    if let Some(class) = reply["error"]["data"]["class"].as_str().map(str::to_owned) {
        reply["error"]["message"] = json!(format!("{} ({class})", message(&class)));
    }
    reply
}

/// The binding and session socket a command line names, or `None`.
fn configured(args: &[String]) -> Option<(crate::mcp_settings::Binding, PathBuf)> {
    let (binding, development, named) = binding_with(args, true)?;
    if named.as_deref().is_some_and(|socket| !socket.is_absolute()) {
        return None;
    }
    let build = crate::relay_build::hook_build(development);
    let socket = session_hook_socket(named.as_deref(), &build)?;
    Some((binding, socket))
}

pub(super) fn run(args: &[String]) -> i32 {
    if args == ["--help"] || args == ["-h"] {
        println!(
            "opencode-mcp --site <origin> --workspace <id> --account <id> [--socket <path>] [--dev]\n\
             App-owned OpenCode MCP transport. No credential arguments."
        );
        return 0;
    }
    let Some((binding, socket)) = configured(args) else {
        eprintln!("Invalid OpenCode MCP configuration, or Agent Relay is not available.");
        return 2;
    };
    let dispatch = Arc::new(move |request: &Value| {
        let body =
            serde_json::to_vec(&json!({"binding":binding,"request":request})).unwrap_or_default();
        let answer = socket_response(&socket, "POST", super::ROUTE, &body, LOCAL_RESPONSE_BUDGET);
        with_class(reply_as(&request["id"], answer, &message))
    });
    match serve_with(std::io::stdin().lock(), std::io::stdout(), dispatch, true) {
        Ok(()) => 0,
        Err(()) => 2,
    }
}

/// The ticket in Core's answer, or the message to print instead.
fn ticket_from(answer: Result<(u16, Vec<u8>), impl Sized>) -> Result<String, String> {
    let fallback = || message("refused");
    let Ok((status, bytes)) = answer else {
        return Err("Agent Relay is not available.".into());
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| fallback())?;
    if status == 200 && value["ok"] == true {
        return value["data"]["ticket"]
            .as_str()
            .filter(|ticket| super::tickets::well_formed(ticket))
            .map(str::to_owned)
            .ok_or_else(fallback);
    }
    let class =
        crate::copilot_dispatch::refusal_class(value["error"]["code"].as_str().unwrap_or(""));
    Err(format!("{} ({class})", message(class)))
}

/// `opencode-mcp-ticket`: reads `{"tool","args"}` on stdin, takes the
/// session from [`super::SESSION_VAR`], and prints the call's ticket.
pub(super) fn ticket(args: &[String]) -> i32 {
    let Some((binding, socket)) = configured(args) else {
        eprintln!("Invalid OpenCode MCP configuration, or Agent Relay is not available.");
        return 2;
    };
    let Some(session) = std::env::var(super::SESSION_VAR)
        .ok()
        .filter(|id| agent_relay_node::relay::opencode::is_session_id(id))
    else {
        eprintln!("Agent Relay could not identify this OpenCode session.");
        return 2;
    };
    let mut input = Vec::new();
    if std::io::stdin()
        .take((256 << 10) + 1)
        .read_to_end(&mut input)
        .is_err()
        || input.len() > 256 << 10
    {
        eprintln!("Invalid OpenCode call.");
        return 2;
    }
    let Ok(call) = serde_json::from_slice::<Value>(&input) else {
        eprintln!("Invalid OpenCode call.");
        return 2;
    };
    let body = json!({"binding": binding, "session": session,
        "tool": call["tool"], "args": call["args"]});
    let answer = socket_response(
        &socket,
        "POST",
        super::TICKET_ROUTE,
        &serde_json::to_vec(&body).unwrap_or_default(),
        TICKET_BUDGET,
    );
    match ticket_from(answer) {
        Ok(ticket) => {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{ticket}").is_err() {
                return 1;
            }
            0
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_tells_the_chat_its_class() {
        let refusal = crate::copilot_dispatch::classified(
            json!({"jsonrpc":"2.0","id":7,"error":{"code":-32000,"message":"generic"}}),
            "opencode_ticket_invalid",
        );
        let out = with_class(refusal);
        let text = out["error"]["message"].as_str().unwrap();
        assert!(text.ends_with(" (opencode_ticket_invalid)"), "{text}");
        assert!(text.contains("Retry the call once"), "{text}");
        let hosted = json!({"jsonrpc":"2.0","id":8,"error":{"code":-32602,"message":"Cloud"}});
        assert_eq!(with_class(hosted.clone()), hosted);
    }

    #[test]
    fn only_a_well_formed_ticket_is_printed() {
        let ticket = format!("oct_{}", "A".repeat(43));
        let ok = |data: Value| {
            ticket_from(Ok::<_, ()>((
                200,
                json!({"ok":true,"data":data}).to_string().into_bytes(),
            )))
        };
        assert_eq!(ok(json!({"ticket": ticket})), Ok(ticket.clone()));
        assert!(ok(json!({"ticket": "secret value"})).is_err());
        let refused = br#"{"ok":false,"error":{"code":"opencode_chat_unverified","message":"x"}}"#;
        let out = ticket_from(Ok::<_, ()>((409, refused.to_vec()))).unwrap_err();
        assert!(out.ends_with("(opencode_chat_unverified)"), "{out}");
        // An unknown code never reaches the output.
        let odd = br#"{"ok":false,"error":{"code":"ses_private","message":"x"}}"#;
        let out = ticket_from(Ok::<_, ()>((409, odd.to_vec()))).unwrap_err();
        assert!(
            out.ends_with("(refused)") && !out.contains("ses_private"),
            "{out}"
        );
        assert!(ticket_from(Err::<(u16, Vec<u8>), _>(())).is_err());
    }

    #[test]
    fn the_command_line_takes_a_socket_but_no_credentials() {
        let parse = |args: &[&str]| {
            binding_with(
                &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
                true,
            )
        };
        let base = [
            "--site",
            "https://agentrelay.example",
            "--workspace",
            "w",
            "--account",
            "a",
        ];
        assert!(parse(&[&base[..], &["--socket", "/tmp/r.sock", "--dev"]].concat()).is_some());
        assert!(parse(&[&base[..], &["--token", "secret"]].concat()).is_none());
    }
}
