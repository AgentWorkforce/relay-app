//! `claude-attestation-hook`: Agent Relay's Claude Code PreToolUse
//! hook, run before each hosted Agent Relay MCP tool call.
use agent_relay_node::relay::cli::{session_hook_socket, socket_response};
use anyhow::Result;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

/// Includes the core's handoff to Cloud (`HANDOFF_TIMEOUT`), within the
/// hook's own 5 seconds.
const TIMEOUT: Duration = Duration::from_secs(4);

/// Gets the current chat's proof. Once the core has handed it to Cloud the
/// hook prints nothing, so the call goes out exactly as Claude made it;
/// against an older Cloud it adds the proof to the arguments. A join without
/// verified desktop identity is denied with local registration guidance.
/// Registration itself remains a separate command under Claude's normal
/// permission policy; a PreToolUse hook must not register a chat before the person can approve the tool call.
/// `server` is a profile build's own server, which cloud connector calls are
/// redirected to, together with every other build's whose hook is installed
/// in the same Claude login.
pub fn run(socket: Option<&Path>, development: bool, server: Option<&str>) -> Result<()> {
    let server = super::local_server(server);
    let remote = super::remote_session(|name| std::env::var(name).ok());
    let mut input = Vec::new();
    let _ = std::io::stdin().take(4 << 20).read_to_end(&mut input);
    let output = serde_json::from_slice::<Value>(&input)
        .ok()
        .and_then(|input| {
            // A profile build's hook always names its socket (`--socket`); only
            // Agent Relay's and Dev's read their own pointer.
            let build = crate::relay_build::hook_build(development);
            let socket = session_hook_socket(socket, &build);
            output_among(
                &input,
                socket.as_deref(),
                server,
                installed_servers,
                remote,
                |body| {
                    socket_response(socket.as_deref()?, "POST", super::ROUTE, body, TIMEOUT).ok()
                },
            )
        });
    if let Some(output) = output {
        let mut stdout = std::io::stdout();
        stdout.write_all(&serde_json::to_vec(&output)?)?;
        stdout.write_all(b"\n")?;
    }
    Ok(())
}

/// The local servers whose identity hooks are installed in the Claude login
/// this hook runs under (`CLAUDE_CONFIG_DIR`, else `~/.claude`), read only
/// when a cloud connector call is denied. Nothing when it cannot be read.
fn installed_servers() -> Vec<String> {
    let Ok(home) = agent_relay_node::relay::paths::home() else {
        return Vec::new();
    };
    let config = agent_relay_node::relay::claude::ClaudeConfig::from_env(
        &|key| std::env::var(key).ok(),
        &home,
    );
    std::fs::read_to_string(config.home.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|settings| super::installed_servers(&settings))
        .unwrap_or_default()
}

fn is_join(input: &Value) -> bool {
    input["hook_event_name"] == "PreToolUse"
        && input["tool_name"].as_str().and_then(super::hook_tool) == Some("join_relay")
}

fn denied(reason: impl Into<String>) -> Value {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "deny",
        "permissionDecisionReason": reason.into(),
    }})
}

/// The core could not reach Cloud in time, or Cloud failed: a later call
/// usually gets through.
const HANDOFF_RETRY: &str = "Agent Relay could not deliver this chat's proof to the hosted service: it did not answer in time or failed. Wait a moment and retry this tool call. If it keeps failing, tell the person that Agent Relay's hosted service is not answering in time.";

const RETRY: &str ="Agent Relay could not verify this chat's desktop identity. Keep the Agent Relay desktop app open and retry this join. Do not substitute a hosted account identity or report that this chat has joined.";

/// A local Claude Code chat must not register or act on the relay through a
/// cloud Agent Relay connector (`mcp__claude_ai_Agent_Relay__*`) or the
/// Claude Code on the web plugin (`*agent-relay-sessions__*`); it is sent to
/// `server`, this build's own, and every other local build's whose hook is
/// `installed` in the same login: each of those hooks matches the call too,
/// and all of them give the same answer ([`super::redirect_servers`]).
/// Identity-free tools (such as `open_shared_sessions` and session search)
/// and a remote Claude Code on the web session, which has only the web
/// plugin, are left alone.
fn denied_cloud_connector(
    input: &Value,
    server: &str,
    installed: impl FnOnce() -> Vec<String>,
    remote: bool,
) -> Option<Value> {
    if remote || input["hook_event_name"] != "PreToolUse" {
        return None;
    }
    let full = input["tool_name"].as_str()?;
    let tool = super::cloud_connector_tool(full)?;
    if !super::needs_proof(tool) {
        return None;
    }
    let locals: Vec<String> = super::redirect_servers(server, &installed())
        .iter()
        .map(|server| format!("mcp__{server}__{tool}"))
        .collect();
    let (local, unavailable) = match locals.as_slice() {
        [local] => (
            local.clone(),
            format!("If {local} is not available in this session"),
        ),
        [first @ .., last] => (
            format!("one of {} or {last}", first.join(", ")),
            "If none of them is available in this session".into(),
        ),
        [] => return None,
    };
    let reason = if tool == "join_relay" {
        format!(
            "Do not use the cloud Agent Relay connector ({full}) to join or register on the relay from a local Claude Code chat. Call {local} with the same arguments instead so this chat registers locally with Agent Relay Desktop and uses its verified local identity. {unavailable}, reload MCP or start a new Claude session after connecting Claude Code in Agent Relay Settings; do not register through the cloud connector or report that this chat has joined."
        )
    } else {
        format!(
            "Do not use the cloud Agent Relay connector ({full}) to act on the relay from a local Claude Code chat. Call {local} instead so Agent Relay Desktop can verify this chat's local identity. {unavailable}, reload MCP or start a new Claude session after connecting Claude Code in Agent Relay Settings; do not fall back to the cloud connector."
        )
    };
    Some(denied(reason))
}

#[cfg(test)]
pub(crate) fn output(input: &Value, ask: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Option<Value> {
    output_at(input, None, super::SERVER, false, |body| {
        ask(body).map(|reply| (200, reply))
    })
}

#[cfg(test)]
pub(crate) fn output_at(
    input: &Value,
    socket: Option<&Path>,
    server: &str,
    remote: bool,
    ask: impl FnOnce(&[u8]) -> Option<(u16, Vec<u8>)>,
) -> Option<Value> {
    output_among(input, socket, server, Vec::new, remote, ask)
}

/// The hook's output for `input`; `installed` lists the local servers whose
/// hooks share this Claude login, asked only for a cloud connector denial.
pub(crate) fn output_among(
    input: &Value,
    socket: Option<&Path>,
    server: &str,
    installed: impl FnOnce() -> Vec<String>,
    remote: bool,
    ask: impl FnOnce(&[u8]) -> Option<(u16, Vec<u8>)>,
) -> Option<Value> {
    if let Some(denial) = denied_cloud_connector(input, server, installed, remote) {
        return Some(denial);
    }
    match signed_output(input, socket, ask).unwrap_or(Outcome::Unsigned) {
        Outcome::HandedOff => None,
        Outcome::Output(output) => Some(output),
        Outcome::Unsigned => is_join(input).then(|| denied(RETRY)),
    }
}

/// What the hook prints for one call.
enum Outcome {
    /// Cloud holds the proof: nothing, so the call is left unchanged.
    HandedOff,
    /// A denial, or the arguments with the proof for a Cloud without the handoff.
    Output(Value),
    /// No proof: a join is denied, any other call goes out unsigned.
    Unsigned,
}

/// The async handoff: the core hands the proof to Cloud in the background,
/// and Cloud waits for it, so the call goes out unchanged now.
fn pending_handoff(status: u16, response: &Value) -> bool {
    status == 200 && response["data"]["handoff"] == true && response["data"]["pending"] == true
}

fn signed_output(
    input: &Value,
    socket: Option<&Path>,
    ask: impl FnOnce(&[u8]) -> Option<(u16, Vec<u8>)>,
) -> Option<Outcome> {
    let request = super::hook_request(input)?;
    let (status, body) = ask(&serde_json::to_vec(&request).ok()?)?;
    let response: Value = serde_json::from_slice(&body).ok()?;
    match status {
        503 if response["ok"] == false && response["error"]["code"] == "handoff_failed" => {
            return Some(Outcome::Output(denied(HANDOFF_RETRY)));
        }
        409 if response["ok"] == false && response["error"]["code"] == "handoff_refused" => {
            // The core's message is one of a fixed set naming the lasting
            // cause; retrying the same call would only be refused again.
            let cause = response["error"]["message"]
                .as_str()
                .map(str::trim)
                .filter(|message| !message.is_empty() && message.len() <= 600)
                .unwrap_or("The hosted service refused this chat's proof.");
            return Some(Outcome::Output(denied(format!(
                "{cause} Do not retry this tool call until that is done; tell the person what is needed."
            ))));
        }
        409 if response["ok"] == false && response["error"]["code"] == "claude_identity_stale" => {
            return Some(Outcome::Output(denied(
                "Agent Relay could not confirm this chat's current desktop identity. Wait a moment and retry this tool call.",
            )));
        }
        200 | 400 | 403 | 409 => {}
        _ => return None,
    }
    if pending_handoff(status, &response) {
        // A join is never pending: it waits for its proof, and is denied
        // without one.
        return (!is_join(input)).then_some(Outcome::HandedOff);
    }
    let Some(proof) = response["data"]["attestation"]
        .as_str()
        .filter(|p| compact_jws(p))
    else {
        return refused_join(input, socket, &response);
    };
    if request.get("registration").is_some() && response["data"]["native_join"] != true {
        return None;
    }
    if response["data"]["handoff"] == true {
        // Cloud matches the proof by Claude's tool_use_id, and accepts a
        // native join's own name, so the call needs no change.
        return Some(Outcome::HandedOff);
    }
    let mut output = super::hook_output(input, proof)?;
    if is_join(input) && response["data"]["native_join"] == true {
        // The core verified that the requested name is already this chat's
        // local name. Hosted native joins use that identity, never a new name.
        let arguments = output["hookSpecificOutput"]["updatedInput"].as_object_mut()?;
        arguments.remove("name");
        arguments.remove("description");
    }
    Some(Outcome::Output(output))
}

/// A compact JWS: three non-empty base64url parts.
fn compact_jws(proof: &str) -> bool {
    let parts: Vec<_> = proof.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
}

/// The denial for a join the core would not sign, or `None` (any other call
/// goes out unsigned).
fn refused_join(input: &Value, socket: Option<&Path>, response: &Value) -> Option<Outcome> {
    if !is_join(input) {
        return None;
    }
    let reason = match response["error"]["code"].as_str()? {
        "not_a_relay_session" | "registration_required" => {
            let name = input["tool_input"]["name"].as_str().filter(|name| !name.trim().is_empty());
            if let (Some(socket), Some(name)) = (socket, name) {
                let run = registration_advice(&std::env::current_exe().ok()?, socket, &input["tool_input"], cfg!(windows))?;
                format!("This Claude chat must register locally under the approved name {name:?} before hosted Relay can verify its identity. {run} through the normal command permission check; do not bypass that check. This registers only this chat and shares its conversation with the workspace. After it succeeds, retry join_relay without name or description. Do not run the command from a separate terminal, substitute another chat ID, or use a hosted account identity.")
            } else {
                "This Claude chat has not joined Agent Relay Desktop. Ask the person what name to use, then call join_relay with that name to get its local registration command. Do not substitute a hosted account identity.".into()
            }
        }
        "invalid_name" | "name_taken" => "This Claude chat could not join under the requested name. Ask the person to choose an available name using 2–48 lowercase letters, digits and single dashes, then retry join_relay with that name.".into(),
        "not_allowed" => "This Claude chat cannot register while Let sessions put themselves on the relay is off. Ask the person to enable it in Agent Relay Settings or put this session on the relay in the app, then retry.".into(),
        _ => return None,
    };
    Some(Outcome::Output(denied(reason)))
}

/// Which command to run, and from where. Claude Code's shell tool on Windows
/// is Git Bash, or PowerShell when Git for Windows is missing, so `windows`
/// also gives the PowerShell form; elsewhere it is always a POSIX shell.
pub(super) fn registration_advice(
    executable: &Path,
    socket: &Path,
    arguments: &Value,
    windows: bool,
) -> Option<String> {
    let command = registration_command_for(executable, socket, arguments)?;
    if !windows {
        return Some(format!("Run {command} from this chat's own shell tool,"));
    }
    let powershell = powershell_registration_command_for(executable, socket, arguments)?;
    Some(format!("Run {command} from this chat's own shell tool in Git Bash, or {powershell} if that tool is PowerShell,"))
}

/// The probe's `register` command as POSIX shell words.
pub(super) fn registration_command_for(
    executable: &Path,
    socket: &Path,
    arguments: &Value,
) -> Option<String> {
    Some(
        registration_words(executable, socket, arguments)?
            .iter()
            .map(|word| agent_relay_node::relay::outbound::shell_quote(word))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// The probe's `register` command for PowerShell: `&` runs the quoted
/// program, and every word is single-quoted with each apostrophe doubled,
/// PowerShell's own escape. The POSIX `'"'"'` form splits into three
/// arguments there.
pub(super) fn powershell_registration_command_for(
    executable: &Path,
    socket: &Path,
    arguments: &Value,
) -> Option<String> {
    let words = registration_words(executable, socket, arguments)?;
    Some(format!(
        "& {}",
        words.iter().map(|word| powershell_quote(word)).collect::<Vec<_>>().join(" ")
    ))
}

/// One PowerShell single-quoted string. PowerShell also ends a single-quoted
/// string at the typographic single quotes, so those are doubled too.
pub(super) fn powershell_quote(word: &str) -> String {
    let mut quoted = String::from("'");
    for c in word.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

/// The probe's `register` command, one word each. It takes the name and
/// description as plain words: no JSON body and no `/register` route
/// argument. A JSON body lost its double quotes in Windows PowerShell 5.1
/// (`invalid_json`), and Git Bash rewrote `/register` into a Windows path
/// (customer-success #8/#4, #12). The name and description are joined to
/// their flags (`--description=<value>`), so a value starting with `-` is
/// never read as a flag.
fn registration_words(executable: &Path, socket: &Path, arguments: &Value) -> Option<Vec<String>> {
    if !executable.is_absolute() || !socket.is_absolute() {
        return None;
    }
    let mut words = vec![
        executable.to_str()?.to_string(),
        "register".into(),
        "--socket".into(),
        socket.to_str()?.to_string(),
        format!("--name={}", arguments.get("name")?.as_str()?),
    ];
    if let Some(description) = arguments.get("description").and_then(Value::as_str) {
        words.push(format!("--description={description}"));
    }
    words.extend(["--mcp".into(), agent_relay_node::relay::hosted_mcp::SERVER_NAME.into()]);
    Some(words)
}

/// `claude-attestation-hook [--server <name>] [--socket <path>] [--dev]`.
pub fn main(arguments: &[String]) -> i32 {
    let dev = arguments.iter().any(|argument| argument == "--dev");
    let value = |flag: &str| {
        arguments
            .iter()
            .position(|argument| argument == flag)
            .and_then(|at| arguments.get(at + 1))
    };
    let socket = value("--socket").map(Path::new);
    let server = value("--server").map(String::as_str);
    match run(socket, dev, server) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}
