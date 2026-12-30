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
//! call of this helper incarnation. Framing is local: 1 MiB lines, eight
//! request workers, and inline control notifications even at request capacity.
use super::transport::ROUTE;
use crate::copilot_dispatch::stdio::binding_with;
use crate::mcp_settings::Binding;
use agent_relay_node::relay::cli::{session_hook_socket, socket_response};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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

const FRAME: u64 = 1 << 20;
const MAX_IN_FLIGHT: usize = 8;

fn frame(input: &mut impl BufRead) -> Result<Option<Option<Value>>, ()> {
    let mut line = String::new();
    if input.take(FRAME + 1).read_line(&mut line).map_err(|_| ())? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > FRAME || !line.ends_with('\n') {
        return Err(());
    }
    Ok(Some(serde_json::from_str(&line).ok()))
}

fn identifier(request: &Value) -> Option<String> {
    match request.get("id")? {
        Value::String(s) if !s.is_empty() && s.len() <= 128 => Some(format!("s:{s}")),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(format!("n:{n}")),
        _ => None,
    }
}

fn error(id: &Value, code: i32, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn write(output: &mut impl Write, value: &Value) -> Result<(), ()> {
    serde_json::to_writer(&mut *output, value).map_err(|_| ())?;
    output
        .write_all(b"\n")
        .and_then(|()| output.flush())
        .map_err(|_| ())
}

/// Request capacity never consumes the reader's control path. Notifications
/// are forwarded synchronously, in input order, without allocating a worker.
/// EOF/framing failure closes Core's fence before waiting for blocked workers.
pub(crate) fn serve(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    binding: Binding,
    post: Arc<dyn Fn(&[u8]) -> Result<(u16, Vec<u8>), ()> + Send + Sync>,
) -> Result<(), ()> {
    let output = Arc::new(Mutex::new(output));
    let active = Arc::new(Mutex::new(BTreeSet::new()));
    let mut workers = Vec::<std::thread::JoinHandle<()>>::new();
    let served = (|| {
        while let Some(request) = frame(&mut input)? {
            let Some(request) = request else {
                write(
                    &mut *output.lock().map_err(|_| ())?,
                    &error(&Value::Null, -32700, "Invalid MCP JSON."),
                )?;
                continue;
            };
            if !request.is_object() {
                write(
                    &mut *output.lock().map_err(|_| ())?,
                    &error(
                        &Value::Null,
                        -32600,
                        "Batched or non-object MCP requests are not supported.",
                    ),
                )?;
                continue;
            }
            if request.get("id").is_none() {
                let _ = post(&envelope(&binding, &request));
                continue;
            }
            let Some(id) = identifier(&request) else {
                write(
                    &mut *output.lock().map_err(|_| ())?,
                    &error(&Value::Null, -32600, "Invalid MCP request identifier."),
                )?;
                continue;
            };
            let mut live = active.lock().map_err(|_| ())?;
            if live.len() >= MAX_IN_FLIGHT || !live.insert(id.clone()) {
                drop(live);
                write(
                    &mut *output.lock().map_err(|_| ())?,
                    &error(
                        &request["id"],
                        -32000,
                        "MCP request capacity or duplicate identifier.",
                    ),
                )?;
                continue;
            }
            drop(live);
            workers.retain(|worker| !worker.is_finished());
            let (output, active, post, binding) = (
                output.clone(),
                active.clone(),
                post.clone(),
                binding.clone(),
            );
            workers.push(std::thread::spawn(move || {
                let response = reply(&request["id"], post(&envelope(&binding, &request)));
                if let Ok(mut output) = output.lock() {
                    let _ = write(&mut *output, &response);
                }
                if let Ok(mut active) = active.lock() {
                    active.remove(&id);
                }
            }));
        }
        Ok(())
    })();
    let _ = post(&closed(&binding));
    for worker in workers {
        let _ = worker.join();
    }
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
