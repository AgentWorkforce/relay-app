//! The app-owned native Claude Chat MCP helper Claude Desktop launches.
//!
//! It is a credential-free forwarder: each bounded stdio frame is posted to
//! Core's peer-authenticated session socket at [`ROUTE`], and Core's answer is
//! written back. It reads no token, cookie, Claude login or provider data and
//! accepts no credential, sender or identity argument. The only socket it
//! uses is the installer's explicit `--socket` (each site profile has its
//! own Core), or the default installation's pointer when the installer wrote
//! none; nothing in an MCP request can name one. At end of
//! input it tells Core the connection closed, which retires every queued
//! call of this helper incarnation. Framing (1 MiB lines, 8 in flight,
//! batches refused) is `copilot_dispatch::stdio`'s.
use super::transport::ROUTE;
use crate::copilot_dispatch::stdio::{binding_with, serve_with, Dispatch};
use crate::mcp_settings::Binding;
use agent_relay_node::relay::cli::{session_hook_socket, socket_response};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Queuing is local and immediate; nothing waits on the provider here.
const RESPONSE_BUDGET: Duration = Duration::from_secs(15);
const MAX_RESPONSE: usize = 1 << 20;

const REFUSED: &str =
    "Agent Relay could not queue this native call. No action has run. Do not repeat an ambiguous send.";

/// Core's answer to one forwarded frame. Anything but an `ok` envelope with
/// a JSON-RPC response (or `null` for a notification) becomes one static
/// refusal: no Core text, path, id or value passes through.
pub(crate) fn reply<E>(id: &Value, answer: Result<(u16, Vec<u8>), E>) -> Value {
    if let Ok((200, bytes)) = &answer {
        if bytes.len() <= MAX_RESPONSE {
            if let Ok(value) = serde_json::from_slice::<Value>(bytes) {
                let data = &value["data"];
                if value["ok"] == true
                    && (data.is_null()
                        || (data.is_object() && data["jsonrpc"] == "2.0" && data["id"] == *id))
                {
                    return data.clone();
                }
            }
        }
    }
    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":REFUSED}})
}

fn envelope(binding: &Binding, request: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"binding":binding,"request":request})).unwrap_or_default()
}

fn closed(binding: &Binding) -> Vec<u8> {
    serde_json::to_vec(&json!({"binding":binding,"closed":true})).unwrap_or_default()
}

/// Serve `input` until it ends, posting through `post`, then report close.
pub(crate) fn serve(
    input: impl std::io::BufRead,
    output: impl std::io::Write + Send + 'static,
    binding: Binding,
    post: Arc<dyn Fn(&[u8]) -> Result<(u16, Vec<u8>), ()> + Send + Sync>,
) -> Result<(), ()> {
    let forward = post.clone();
    let framed = binding.clone();
    let dispatch: Dispatch = Arc::new(move |request: &Value| {
        let answer = forward(&envelope(&framed, request));
        reply(&request["id"], answer)
    });
    let served = serve_with(input, output, dispatch, true);
    // Always tell Core, even after a framing error: queued work must not
    // outlive the transport that issued it.
    let _ = post(&closed(&binding));
    served
}

/// The installer's binding, build and the socket to post to: its explicit
/// `--socket` when present, else the default installation's pointer.
/// Repeated or unknown arguments refuse.
pub(crate) fn configuration(
    args: &[String],
    pointed: impl FnOnce(bool) -> Option<PathBuf>,
) -> Option<(Binding, PathBuf)> {
    let (binding, development, explicit) = binding_with(args, true)?;
    // Core's peer check also compares this argv exactly with the installer's.
    if explicit
        .as_deref()
        .is_some_and(|s| s.as_os_str().is_empty())
    {
        return None;
    }
    let socket = match explicit {
        Some(socket) => socket,
        None => pointed(development)?,
    };
    Some((binding, socket))
}

pub(crate) fn run(args: &[String]) -> i32 {
    if args == ["--help"] || args == ["-h"] {
        println!("claude-chat-mcp --site <origin> --workspace <id> --account <id> [--dev] [--socket <path>]\nApp-owned native Claude Chat MCP transport. No credential arguments.");
        return 0;
    }
    let mut unavailable = false;
    let Some((binding, socket)) = configuration(args, |development| {
        let build = crate::relay_build::hook_build(development);
        let socket = session_hook_socket(None, &build);
        unavailable = socket.is_none();
        socket
    }) else {
        eprintln!(
            "{}",
            if unavailable {
                "Agent Relay is not available."
            } else {
                "Invalid Claude Chat MCP configuration."
            }
        );
        return 2;
    };
    let post = Arc::new(move |body: &[u8]| {
        socket_response(&socket, "POST", ROUTE, body, RESPONSE_BUDGET).map_err(|_| ())
    });
    match serve(std::io::stdin().lock(), std::io::stdout(), binding, post) {
        Ok(()) => 0,
        Err(()) => 2,
    }
}

/// Entry point when Claude Desktop launches `<app helper> claude-chat-mcp …`.
pub fn main(args: &[String]) -> i32 {
    run(args)
}

#[cfg(test)]
#[path = "transport/stdio_tests.rs"]
mod tests;
