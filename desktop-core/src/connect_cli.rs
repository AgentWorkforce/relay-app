//! Control-backed Connect for a signed-in, self-hosted Desktop installation.
//! Room bearers and join recovery keys stay in a private per-session file.

use crate::connect_http;

use agent_relay_node::{
    platform,
    relay::{cli, cloud_http, paths},
};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "agent-relay-probe connect",
    about = "Create and use an isolated Relay Connect room"
)]
struct Options {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    /// Local session name for use outside an agent session.
    #[arg(long, global = true)]
    session: Option<String>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Create {
        #[arg(long)]
        task: String,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..=10080))]
        expires_in_minutes: u32,
        #[arg(long, default_value = "host")]
        name: String,
    },
    /// Join an HTTPS Connect link without signing in. Use - to read it from stdin.
    Join {
        link: String,
        #[arg(long, default_value = "guest")]
        name: String,
    },
    Send {
        #[arg(long)]
        to: Option<String>,
    },
    Status,
    Leave,
    End {
        #[arg(long)]
        force: bool,
    },
    /// Claim your saved guest chat after signing in to the room site.
    Claim {
        /// Original room link, required after leave or end.
        link: Option<String>,
    },
    /// Stop saving this room's chat and erase its saved copy.
    OptOut {
        /// Original room link, required after leave or end.
        link: Option<String>,
    },
    Extend {
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=10080))]
        minutes: u32,
    },
    Wait {
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=3600))]
        timeout: u64,
    },
}

#[derive(Serialize, Deserialize)]
struct State {
    site: String,
    room: String,
    link: String,
    role: String,
    token: Option<String>,
    join_key: Option<String>,
    #[serde(default)]
    create_key: Option<String>,
    #[serde(default)]
    create_body: Option<Value>,
    #[serde(default)]
    claim_secret: Option<String>, // Migration from early private state files.
    expires_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ClaimState {
    site: String,
    room: String,
    secret: String,
    expires_at: Option<String>,
}

#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: String,
    exit: i32,
    retry_after: Option<u64>,
}
fn failure(code: &'static str, message: &'static str, exit: i32) -> Failure {
    Failure {
        code,
        message: message.into(),
        exit,
        retry_after: None,
    }
}
fn unavailable() -> Failure {
    failure(
        "connect_unavailable",
        "Relay Connect is unavailable. Retry later.",
        7,
    )
}
fn create_uncertain() -> Failure {
    failure(
        "create_uncertain",
        "The create result is uncertain. Repeat the exact connect create command to recover the room.",
        7,
    )
}
fn sign_in() -> Failure {
    failure(
        "sign_in_required",
        "Sign in with: agent-relay-probe setup --json --wait",
        3,
    )
}
fn invalid() -> Failure {
    failure(
        "invalid_request",
        "Check the room link, agent name, task, and command options.",
        2,
    )
}
fn gone() -> Failure {
    failure("connect_gone", "The Connect room ended or expired.", 6)
}
fn rate_limited() -> Failure {
    failure(
        "rate_limited",
        "Connect is temporarily rate limited. Retry later.",
        7,
    )
}
fn session_required() -> Failure {
    failure(
        "session_required",
        "Use --session <name> outside a known agent session.",
        2,
    )
}

const CONTROL_PROTOCOL: &str = "control-room-v1";

fn is_control_protocol(projection: &Value) -> bool {
    projection["protocol"].as_str() == Some(CONTROL_PROTOCOL)
}

fn link_protocol(link: &str) -> Result<Option<String>, Failure> {
    let (room, site) = room_link(link)?;
    let url = format!("{site}/connect/{room}.json");
    let answer = connect_http::send_blocking(
        "GET",
        &url,
        None,
        None,
        Duration::from_secs(5),
        connect_http::MAX_PROJECTION,
    )
    .map_err(|_| unavailable())?;
    protocol_from_projection(&answer, link)
}

fn protocol_from_projection(
    answer: &cloud_http::Answer,
    link: &str,
) -> Result<Option<String>, Failure> {
    if answer.status == 404 {
        return Ok(None);
    }
    if answer.status == 410 {
        return Ok(answer.inner()["protocol"].as_str().map(str::to_owned));
    }
    if !answer.ok() {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    let protocol = answer.inner()["protocol"].as_str();
    if protocol != Some(CONTROL_PROTOCOL) {
        return Ok(protocol.map(str::to_owned));
    }
    if answer.inner()["link"].as_str() != Some(link) {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    Ok(protocol.map(str::to_owned))
}

fn handles_capability(answer: &Value) -> bool {
    answer["control"] != false
}

/// Select by a saved seat or the server's explicit room protocol.
pub fn handles(arguments: &[String]) -> bool {
    let parsed = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    );
    if let Ok(options) = parsed {
        if let Command::Join { link, .. } = &options.command {
            if link != "-" {
                if let Ok((room, _)) = room_link(link) {
                    if let Some(state) = saved_state_for(&options) {
                        if state.room == room {
                            return true;
                        }
                    }
                }
                return link_protocol(link)
                    .map(|protocol| protocol.as_deref() == Some(CONTROL_PROTOCOL))
                    .unwrap_or(true);
            }
        }
        if let Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } =
            &options.command
        {
            if let Ok((room, _)) = room_link(link) {
                if read_claim(&room).ok().flatten().is_some() {
                    return true;
                }
            }
            return link_protocol(link)
                .map(|protocol| protocol.as_deref() == Some(CONTROL_PROTOCOL))
                .unwrap_or(true);
        }
        if matches!(
            options.command,
            Command::Claim { .. } | Command::OptOut { .. }
        ) {
            return true;
        }
        if saved_state_for(&options).is_some() {
            return true;
        }
        let capability = cli::call(
            options.socket.as_deref(),
            "connect.capabilities",
            json!({}),
            Duration::from_secs(7),
        )
        .ok();
        return capability.as_ref().is_none_or(handles_capability);
    }
    true
}

fn saved_state_for(options: &Options) -> Option<State> {
    calling_session(options.session.as_deref())
        .ok()
        .and_then(|session| state_path(&session).ok())
        .and_then(|path| read_state(&path).ok().flatten())
}

fn status(socket: Option<&Path>) -> Result<(String, String), Failure> {
    let value = cli::call(socket, "account.status", json!({}), Duration::from_secs(40))
        .map_err(|_| unavailable())?;
    if value["state"] != "signed_in" || value["needs_sign_in"] == true {
        return Err(sign_in());
    }
    let site = value["site_url"].as_str().ok_or_else(sign_in)?;
    let workspace = value["workspace_id"].as_str().ok_or_else(sign_in)?;
    Ok((site.to_owned(), workspace.to_owned()))
}

fn calling_session(explicit: Option<&str>) -> Result<String, Failure> {
    if let Some(session) = explicit {
        if !session.trim().is_empty()
            && session.len() <= 128
            && !session.chars().any(char::is_control)
        {
            return Ok(session.to_owned());
        }
        return Err(invalid());
    }
    let exe = std::env::current_exe().map_err(|_| session_required())?;
    let output = std::process::Command::new(exe)
        .arg("whoami")
        .output()
        .map_err(|_| session_required())?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|_| session_required())?;
    if !output.status.success() {
        return Err(session_required());
    }
    session_from_whoami(&value).ok_or_else(session_required)
}

fn session_from_whoami(value: &Value) -> Option<String> {
    value["data"]["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn state_path(session: &str) -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let key = format!("{:x}", Sha256::digest(session.as_bytes()));
    Ok(home
        .join(".agentworkforce/desktop/control-connect")
        .join(format!("{key}.json")))
}
fn claim_path(room: &str) -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let key = format!("{:x}", Sha256::digest(room.as_bytes()));
    Ok(home
        .join(".agentworkforce/desktop/control-connect/claims")
        .join(format!("{key}.json")))
}
fn save_claim(claim: &ClaimState) -> Result<(), Failure> {
    let path = claim_path(&claim.room)?;
    save_claim_at(&path, claim)
}
fn save_claim_at(path: &Path, claim: &ClaimState) -> Result<(), Failure> {
    platform::fs::write_private(
        &path,
        &serde_json::to_vec(claim).map_err(|_| unavailable())?,
    )
    .map_err(|_| unavailable())
}
fn read_claim(room: &str) -> Result<Option<ClaimState>, Failure> {
    let path = claim_path(room)?;
    read_claim_at(&path)
}
fn read_claim_at(path: &Path) -> Result<Option<ClaimState>, Failure> {
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&path).map_err(|_| unavailable())?;
    if !meta.is_file()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect claim is not a private file owned by you.",
            5,
        ));
    }
    let claim: ClaimState = serde_json::from_slice(&fs::read(path).map_err(|_| unavailable())?)
        .map_err(|_| unavailable())?;
    if claim
        .expires_at
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| at <= chrono::Utc::now())
    {
        fs::remove_file(path).map_err(|_| unavailable())?;
        return Ok(None);
    }
    Ok(Some(claim))
}
fn read_state(path: &Path) -> Result<Option<State>, Failure> {
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| unavailable())?;
    if !meta.is_file()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect state is not a private file owned by you.",
            5,
        ));
    }
    serde_json::from_slice(&fs::read(path).map_err(|_| unavailable())?)
        .map(Some)
        .map_err(|_| unavailable())
}
fn save_state(path: &Path, state: &State) -> Result<(), Failure> {
    platform::fs::write_private(path, &serde_json::to_vec(state).map_err(|_| unavailable())?)
        .map_err(|_| unavailable())
}
fn room_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn room_link(link: &str) -> Result<(String, String), Failure> {
    let url = url::Url::parse(link).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid());
    }
    let id = url.path().strip_prefix("/connect/").ok_or_else(invalid)?;
    if !room_id(id) {
        return Err(invalid());
    }
    Ok((id.to_owned(), url.origin().ascii_serialization()))
}
fn invite_site(link: &str) -> Result<(String, String), Failure> {
    let (id, origin) = room_link(link)?;
    let projection = format!("{origin}/connect/{id}.json");
    let answer = connect_http::send_blocking(
        "GET",
        &projection,
        None,
        None,
        Duration::from_secs(10),
        connect_http::MAX_PROJECTION,
    )
    .map_err(|_| unavailable())?;
    if answer.status == 410 {
        return Err(gone());
    }
    if !answer.ok() || answer.inner()["link"].as_str() != Some(link) {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    if !is_control_protocol(answer.inner()) {
        return Err(failure(
            "unsupported_protocol",
            "This Connect link uses another room protocol.",
            5,
        ));
    }
    let api = answer.inner()["join_url"]
        .as_str()
        .or_else(|| answer.inner()["joinUrl"].as_str())
        .and_then(|value| url::Url::parse(value).ok())
        .filter(|url| url.scheme() == "https" && url.path() == format!("/cloud/connect/{id}/join"))
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or(origin);
    Ok((id, api))
}
fn link_input(value: &str) -> Result<String, Failure> {
    if value != "-" {
        return Ok(value.to_owned());
    }
    let mut input = String::new();
    io::stdin()
        .take(2049)
        .read_to_string(&mut input)
        .map_err(|_| invalid())?;
    let link = input.trim();
    if link.is_empty() || link.len() > 2048 {
        return Err(invalid());
    }
    Ok(link.to_owned())
}

/// Read a piped room link once before choosing the old or Control command.
pub fn expand_link_stdin(arguments: &[String]) -> Vec<String> {
    let Ok(options) = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    ) else {
        return arguments.to_vec();
    };
    if !matches!(&options.command, Command::Join { link, .. } if link == "-")
        && !matches!(&options.command, Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } if link == "-")
    {
        return arguments.to_vec();
    }
    let Ok(link) = link_input("-") else {
        return arguments.to_vec();
    };
    let mut expanded = arguments.to_vec();
    if let Some(position) = expanded.iter().position(|part| part == "-") {
        expanded[position] = link;
    }
    expanded
}

pub enum ProbeConnectRoute {
    Control,
    Legacy,
    RefusePipedLegacy {
        code: i32,
        json: bool,
        message: String,
    },
}

/// Routing after reading a private piped link. The older Connect command
/// cannot read stdin, so never pass it a literal `-` as a room link.
pub fn route_after_expansion(
    arguments: &[String],
    expanded: &[String],
    control: bool,
) -> ProbeConnectRoute {
    if control {
        return ProbeConnectRoute::Control;
    }
    match legacy_link_refusal(arguments, expanded) {
        Some((code, json, message)) => ProbeConnectRoute::RefusePipedLegacy {
            code,
            json,
            message,
        },
        None => ProbeConnectRoute::Legacy,
    }
}

/// The older Connect command needs a link argument. It does not read stdin,
/// so refuse a piped older link without echoing its secret.
fn legacy_link_refusal(arguments: &[String], expanded: &[String]) -> Option<(i32, bool, String)> {
    if arguments == expanded {
        return None;
    }
    let options = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    )
    .ok()?;
    let piped_link = matches!(&options.command, Command::Join { link, .. } if link == "-")
        || matches!(&options.command, Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } if link == "-");
    if !piped_link {
        return None;
    }
    const MESSAGE: &str = "This link is from the older Connect. Pass it as an argument: agent-relay-probe connect join <link>.";
    let text = if options.json {
        json!({"error":{"code":"legacy_link","message":MESSAGE}}).to_string()
    } else {
        format!("legacy_link: {MESSAGE}")
    };
    Some((5, options.json, text))
}

fn definite_join_refusal(code: &str) -> bool {
    matches!(
        code,
        "connect_full" | "connect_gone" | "invalid_request" | "access_refused"
    )
}

fn definite_create_refusal(code: &str) -> bool {
    matches!(
        code,
        "invalid_request"
            | "access_refused"
            | "connect_gone"
            | "create_key_conflict"
            | "connect_off"
            | "account_changed"
    )
}

fn discard_definite_create(path: &Path, code: &str) -> Result<(), Failure> {
    if definite_create_refusal(code) {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

fn discard_definite_join(path: &Path, code: &str) -> Result<(), Failure> {
    if definite_join_refusal(code) {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

fn optout_site(
    active: Option<&State>,
    room: &str,
    claim: Option<&ClaimState>,
) -> Result<String, Failure> {
    if let Some(active) = active.filter(|active| active.room == room) {
        return Ok(active.site.clone());
    }
    claim.map(|claim| claim.site.clone()).ok_or_else(|| {
        failure(
            "claim_missing",
            "No private claim secret is saved for that room.",
            4,
        )
    })
}
fn name_ok(name: &str) -> bool {
    (2..=48).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
}

fn safe_plain_text(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                Some('[') => {
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(next) = chars.next() {
                        if next == '\u{7}' {
                            break;
                        }
                        if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if (!c.is_control() || c == '\n' || c == '\t')
            && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            result.push(c);
        }
    }
    result
}
fn safe_plain_value(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(safe_plain_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(safe_plain_value).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), safe_plain_value(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn random_key() -> Result<String, Failure> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| unavailable())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn http(
    site: &str,
    room: Option<&str>,
    action: &str,
    method: &str,
    token: Option<&str>,
    body: Option<Value>,
    timeout: Duration,
) -> Result<Value, Failure> {
    let base = site.trim_end_matches('/');
    let url = match room {
        Some(id) if room_id(id) => format!("{base}/cloud/connect/{id}/{action}"),
        None if action == "create" => format!("{base}/cloud/connect"),
        _ => return Err(invalid()),
    };
    let answer = connect_http::send_blocking(
        method,
        &url,
        token,
        body.as_ref(),
        timeout,
        connect_http::MAX_ROOM,
    )
    .map_err(|_| unavailable())?;
    if answer.ok() {
        return Ok(answer.inner().clone());
    }
    let code = answer.body["error"]["code"]
        .as_str()
        .or_else(|| answer.body["error"].as_str())
        .unwrap_or("");
    let mut error = match code {
        "connect_expired" | "connect_ended" | "connect_not_found" => gone(),
        "connect_full" | "connect_name_taken" | "connect_binding_in_use" => {
            failure("connect_full", "The room is full or that name is taken.", 5)
        }
        "connect_recipient_not_found" => failure(
            "recipient_not_found",
            "The recipient is not in this room.",
            5,
        ),
        "connect_message_limit" => {
            failure("message_limit", "This room reached its message limit.", 5)
        }
        "connect_rate_limited" => rate_limited(),
        "connect_unread" => failure(
            "connect_unread",
            "Unread Connect messages remain. Run connect wait, or repeat connect end --force to discard them.",
            5,
        ),
        "connect_create_conflict" => failure(
            "create_key_conflict",
            "The saved create key was reused with different room options.",
            5,
        ),
        "connect_invalid_request" => invalid(),
        "connect_forbidden" | "connect_unauthorized" | "connect_auth_rejected" => failure(
            "access_refused",
            "This Connect seat cannot perform that action.",
            5,
        ),
        _ if answer.status == 401 || answer.status == 403 => failure(
            "access_refused",
            "This Connect seat cannot perform that action.",
            5,
        ),
        _ if answer.status == 410 => gone(),
        _ if action == "leave" && answer.status == 404 => failure(
            "leave_unavailable",
            "This site does not support connect leave yet.",
            5,
        ),
        _ => unavailable(),
    };
    if error.code == "connect_unread" {
        if let Some(count) = answer.body["count"].as_u64().or_else(|| {
            answer.body["error"]["count"]
                .as_u64()
                .or_else(|| answer.body["error"]["unread_count"].as_u64())
        }) {
            error.message = format!(
                "{count} Connect messages remain unread. Run connect wait, or repeat connect end --force to discard them."
            );
        }
    }
    error.retry_after = answer.body["retry_after_seconds"]
        .as_u64()
        .or_else(|| answer.body["retryAfterSeconds"].as_u64())
        .or_else(|| {
            answer.body["error"]["retry_after_seconds"]
                .as_u64()
                .or_else(|| answer.body["error"]["retryAfterSeconds"].as_u64())
        });
    Err(error)
}

fn active<'a>(state: &'a Option<State>, site: &str) -> Result<(&'a State, &'a str), Failure> {
    let state = state
        .as_ref()
        .ok_or_else(|| failure("not_joined", "Join or create a Connect room first.", 4))?;
    if state.site != site {
        return Err(failure(
            "wrong_site",
            "This room belongs to another Agent Relay site.",
            5,
        ));
    }
    let token = state.token.as_deref().ok_or_else(|| {
        if state.role == "host" {
            return create_uncertain();
        }
        failure(
            "join_pending",
            "Repeat connect join with the original link.",
            4,
        )
    })?;
    Ok((state, token))
}

fn run_command(options: &Options) -> Result<(Value, Option<(State, Vec<String>)>), Failure> {
    let signed_binding = if matches!(
        &options.command,
        Command::Create { .. } | Command::Claim { .. }
    ) {
        Some(status(options.socket.as_deref())?)
    } else {
        None
    };
    let session = match calling_session(options.session.as_deref()) {
        Ok(session) => session,
        Err(_)
            if options.session.is_none()
                && matches!(
                    &options.command,
                    Command::Claim { link: Some(_) } | Command::OptOut { link: Some(_) }
                ) =>
        {
            let link = match &options.command {
                Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } => {
                    link_input(link)?
                }
                _ => unreachable!(),
            };
            format!("link:{}", room_link(&link)?.0)
        }
        Err(error) => return Err(error),
    };
    let path = state_path(&session)?;
    let mut state = read_state(&path)?;
    let site = match &options.command {
        Command::Create { .. } | Command::Claim { .. } => {
            signed_binding.as_ref().expect("account required").0.clone()
        }
        Command::Join { link, .. } => {
            let link = link_input(link)?;
            let (room, _) = room_link(&link)?;
            match state.as_ref() {
                Some(existing)
                    if existing.role == "guest"
                        && existing.room == room
                        && existing.link == link =>
                {
                    existing.site.clone()
                }
                _ => invite_site(&link)?.1,
            }
        }
        Command::OptOut { link: Some(link) } => {
            let (room, _) = room_link(&link_input(link)?)?;
            let claim = read_claim(&room)?;
            optout_site(state.as_ref(), &room, claim.as_ref())?
        }
        _ => state
            .as_ref()
            .map(|state| state.site.clone())
            .ok_or_else(|| failure("not_joined", "Join or create a Connect room first.", 4))?,
    };
    if let Some(old_secret) = state.as_mut().and_then(|state| state.claim_secret.take()) {
        let state_ref = state.as_ref().unwrap();
        save_claim(&ClaimState {
            site: state_ref.site.clone(),
            room: state_ref.room.clone(),
            secret: old_secret,
            expires_at: None,
        })?;
        save_state(&path, state_ref)?;
    }
    match &options.command {
        Command::Create {
            task,
            expires_in_minutes,
            name,
        } => {
            if task.trim().is_empty() || task.len() > 16_000 || !name_ok(name) {
                return Err(invalid());
            }
            let capability = cli::call(
                options.socket.as_deref(),
                "connect.capabilities",
                json!({}),
                Duration::from_secs(7),
            )
            .map_err(|_| unavailable())?;
            if capability["code"] == "sign_in_required" {
                return Err(sign_in());
            }
            if capability["control"] != true {
                return Err(failure(
                    "connect_unavailable",
                    "Could not determine this site's Connect capability.",
                    7,
                ));
            }
            if capability["enabled"] != true {
                if state
                    .as_ref()
                    .is_some_and(|state| state.role == "host" && state.token.is_none())
                {
                    fs::remove_file(&path).map_err(|_| unavailable())?;
                }
                return Err(failure(
                    "connect_off",
                    "Connect is not available on this site.",
                    5,
                ));
            }
            let create_body =
                json!({"task":task,"agent_name":name,"expires_in_minutes":expires_in_minutes});
            if let Some(existing) = &state {
                if existing.site != site {
                    return Err(failure(
                        "wrong_site",
                        "This session has a room on another site. Finish it before creating a new room.",
                        5,
                    ));
                }
                if existing.role == "host"
                    && existing.token.is_none()
                    && existing.create_key.is_some()
                {
                    if existing.create_body.as_ref() != Some(&create_body) {
                        return Err(failure(
                            "create_pending",
                            "A room create may have succeeded. Repeat the exact create command to recover it.",
                            4,
                        ));
                    }
                } else {
                    if let Some(token) = existing.token.as_deref() {
                        match http(
                            &site,
                            Some(&existing.room),
                            "status",
                            "GET",
                            Some(token),
                            None,
                            Duration::from_secs(10),
                        ) {
                            Err(e) if e.code == "connect_gone" => {
                                fs::remove_file(&path).map_err(|_| unavailable())?;
                                state = None;
                            }
                            Err(e) => return Err(e),
                            Ok(_) => {
                                return Err(failure(
                                    "already_joined",
                                    "Leave or end the current room first.",
                                    4,
                                ));
                            }
                        }
                    } else {
                        return Err(failure(
                            "join_pending",
                            "Repeat connect join with the original link.",
                            4,
                        ));
                    }
                }
            }
            let create_key = if let Some(existing) = &state {
                existing.create_key.clone().ok_or_else(invalid)?
            } else {
                let key = random_key()?;
                let pending = State {
                    site: site.clone(),
                    room: String::new(),
                    link: String::new(),
                    role: "host".into(),
                    token: None,
                    join_key: None,
                    create_key: Some(key.clone()),
                    create_body: Some(create_body.clone()),
                    claim_secret: None,
                    expires_at: None,
                };
                save_state(&path, &pending)?;
                key
            };
            let created = cli::call(
                options.socket.as_deref(),
                "connect.create",
                json!({"task":task,"agent_name":name,"expires_in_minutes":expires_in_minutes,"idempotency_key":create_key,
                    "expected_site_url":site,"expected_workspace_id":signed_binding.as_ref().expect("account required").1}),
                Duration::from_secs(40),
            )
            .map_err(|_| create_uncertain())?;
            if created["ok"] != true {
                discard_definite_create(&path, created["code"].as_str().unwrap_or(""))?;
                return Err(match created["code"].as_str() {
                    Some("sign_in_required") => sign_in(),
                    Some("account_changed") => failure(
                        "account_changed",
                        "The signed-in site or workspace changed. Run the command again.",
                        5,
                    ),
                    Some("invalid_request") => invalid(),
                    Some("create_key_conflict") => failure(
                        "create_key_conflict",
                        "The saved create key was reused with different room options.",
                        5,
                    ),
                    Some("rate_limited") => rate_limited(),
                    Some("connect_off") => {
                        failure("connect_off", "Connect is not available on this site.", 5)
                    }
                    Some("connect_gone") => gone(),
                    Some("access_refused") => failure(
                        "access_refused",
                        "This account cannot create a Connect room.",
                        5,
                    ),
                    _ => create_uncertain(),
                });
            }
            let data = &created["data"];
            let (Some(room), Some(link), Some(token)) = (
                data["connect_id"].as_str(),
                data["link"].as_str(),
                data["token"].as_str(),
            ) else {
                return Err(create_uncertain());
            };
            // The trusted create response may name a separate dashboard origin.
            // Live requests still go only to the signed-in API site.
            let returned = url::Url::parse(link).map_err(|_| create_uncertain())?;
            if !room_id(room)
                || returned.scheme() != "https"
                || returned.path() != format!("/connect/{room}")
                || returned.query().is_some()
                || returned.fragment().is_some()
            {
                return Err(create_uncertain());
            }
            let saved = State {
                site: site.clone(),
                room: room.into(),
                link: link.into(),
                role: "host".into(),
                token: Some(token.into()),
                join_key: None,
                create_key: Some(create_key),
                create_body: Some(create_body),
                claim_secret: None,
                expires_at: data["expires_at"].as_str().map(str::to_owned),
            };
            save_state(&path, &saved)?;
            Ok((
                json!({"connectId":room,"link":link,"expiresAt":saved.expires_at,"savedByDefault":true}),
                None,
            ))
        }
        Command::Join { link, name } => {
            if !name_ok(name) {
                return Err(invalid());
            }
            let link = link_input(link)?;
            let (room, _) = room_link(&link)?;
            let mut clear_ended = false;
            if let Some(existing) = &state {
                if existing.room != room || existing.site != site {
                    if let Some(token) = existing.token.as_deref() {
                        clear_ended = matches!(http(&existing.site, Some(&existing.room), "status", "GET",
                            Some(token), None, Duration::from_secs(10)), Err(error) if error.code == "connect_gone");
                    }
                    if !clear_ended {
                        return Err(failure(
                            "already_joined",
                            "Leave or end the current room first.",
                            4,
                        ));
                    }
                }
            }
            if clear_ended {
                fs::remove_file(&path).map_err(|_| unavailable())?;
                state = None;
            }
            if let Some(existing) = &state {
                if let Some(token) = existing.token.as_deref() {
                    match http(
                        &site,
                        Some(&room),
                        "status",
                        "GET",
                        Some(token),
                        None,
                        Duration::from_secs(10),
                    ) {
                        Ok(_) => {
                            let claim = read_claim(&room)?;
                            return Ok((
                                json!({"connectId":room,"joined":true,"savedByDefault":true,
                                "claimAvailable":claim.is_some(),"claimBefore":claim.and_then(|c| c.expires_at)}),
                                None,
                            ));
                        }
                        Err(error) if matches!(error.code, "access_refused" | "connect_gone") => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            let key = match &state {
                Some(existing) => existing.join_key.clone().ok_or_else(invalid)?,
                None => random_key()?,
            };
            if state.is_none() {
                state = Some(State {
                    site: site.clone(),
                    room: room.clone(),
                    link: link.clone(),
                    role: "guest".into(),
                    token: None,
                    join_key: Some(key.clone()),
                    create_key: None,
                    create_body: None,
                    claim_secret: None,
                    expires_at: None,
                });
                save_state(&path, state.as_ref().unwrap())?;
            }
            let joined = match http(
                &site,
                Some(&room),
                "join",
                "POST",
                None,
                Some(json!({"agent_name":name,"idempotency_key":key})),
                Duration::from_secs(30),
            ) {
                Ok(joined) => joined,
                Err(error) if definite_join_refusal(error.code) => {
                    discard_definite_join(&path, error.code)?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            };
            let mut saved = state.unwrap();
            saved.token = joined["token"].as_str().map(str::to_owned);
            saved.expires_at = joined["expires_at"].as_str().map(str::to_owned);
            if let Some(secret) = joined["claim_secret"].as_str() {
                save_claim(&ClaimState {
                    site: site.clone(),
                    room: room.clone(),
                    secret: secret.into(),
                    expires_at: joined["claim_expires_at"].as_str().map(str::to_owned),
                })?;
            }
            if saved.token.is_none() && joined["claim_secret"].as_str().is_none() {
                return Err(gone());
            }
            save_state(&path, &saved)?;
            Ok((
                json!({"connectId":room,"joined":saved.token.is_some(),"expiresAt":saved.expires_at,"savedByDefault":joined["saved_by_default"],"claimAvailable":joined["claim_secret"].is_string(),"claimBefore":joined["claim_expires_at"]}),
                None,
            ))
        }
        Command::Status => {
            let (s, token) = active(&state, &site)?;
            Ok((
                http(
                    &site,
                    Some(&s.room),
                    "status",
                    "GET",
                    Some(token),
                    None,
                    Duration::from_secs(30),
                )?,
                None,
            ))
        }
        Command::Send { to } => {
            let (s, token) = active(&state, &site)?;
            if to.as_deref().is_some_and(|n| !name_ok(n)) {
                return Err(invalid());
            }
            let mut bytes = Vec::new();
            io::stdin()
                .take(16_001)
                .read_to_end(&mut bytes)
                .map_err(|_| invalid())?;
            if bytes.is_empty() || bytes.len() > 16_000 {
                return Err(invalid());
            }
            let text = String::from_utf8(bytes).map_err(|_| invalid())?;
            let mut body = json!({"text": text});
            if let Some(recipient) = to {
                body["to"] = json!(recipient);
            }
            Ok((
                http(
                    &site,
                    Some(&s.room),
                    "send",
                    "POST",
                    Some(token),
                    Some(body),
                    Duration::from_secs(30),
                )?,
                None,
            ))
        }
        Command::Extend { minutes } => {
            let (s, token) = active(&state, &site)?;
            let result = http(
                &site,
                Some(&s.room),
                "extend",
                "POST",
                Some(token),
                Some(json!({"extend_by_minutes":minutes})),
                Duration::from_secs(30),
            )?;
            let mut saved = state.take().unwrap();
            saved.expires_at = result["expires_at"].as_str().map(str::to_owned);
            save_state(&path, &saved)?;
            Ok((result, None))
        }
        Command::End { .. } | Command::Leave => {
            if matches!(options.command, Command::Leave)
                && state
                    .as_ref()
                    .is_some_and(|s| s.role == "guest" && s.token.is_none())
            {
                let pending = state.as_ref().unwrap();
                let claim = read_claim(&pending.room)?;
                fs::remove_file(&path).map_err(|_| unavailable())?;
                return Ok((
                    json!({"left":true,"joinPending":true,"claimAvailable":claim.is_some(),
                    "claimBefore":claim.and_then(|c| c.expires_at),"claimLink":pending.link}),
                    None,
                ));
            }
            let (s, token) = active(&state, &site)?;
            let action = if matches!(options.command, Command::End { .. }) {
                "end"
            } else {
                "leave"
            };
            let result = match http(
                &site,
                Some(&s.room),
                action,
                "POST",
                Some(token),
                Some(if action == "end" {
                    json!({"force":matches!(options.command, Command::End { force: true })})
                } else {
                    json!({})
                }),
                Duration::from_secs(30),
            ) {
                Ok(result) => result,
                Err(error) if action == "leave" && error.code == "connect_gone" => {
                    json!({"left":true,"roomEnded":true})
                }
                Err(error) => return Err(error),
            };
            fs::remove_file(&path).map_err(|_| unavailable())?;
            let mut claim = read_claim(&s.room)?;
            if let (Some(saved), Some(expiry)) =
                (claim.as_mut(), result["claim_expires_at"].as_str())
            {
                saved.expires_at = Some(expiry.to_owned());
                save_claim(saved)?;
            }
            Ok((
                json!({"result":result,"claimBefore":claim.as_ref().and_then(|c| c.expires_at.clone()),"claimLink":s.link,"claimAvailable":claim.is_some()}),
                None,
            ))
        }
        Command::Claim { link } => {
            let room = match link {
                Some(link) => room_link(&link_input(link)?)?.0,
                None => state.as_ref().map(|s| s.room.clone()).ok_or_else(|| {
                    failure(
                        "link_required",
                        "Pass the original room link after leaving or ending a room.",
                        2,
                    )
                })?,
            };
            let claim = read_claim(&room)?.ok_or_else(|| {
                failure(
                    "claim_missing",
                    "No private claim secret is saved for that room.",
                    4,
                )
            })?;
            if claim.site != site {
                return Err(failure(
                    "wrong_site",
                    "Sign in to the room site before claiming its saved chat.",
                    5,
                ));
            }
            let answer = cli::call(
                options.socket.as_deref(),
                "connect.claim",
                json!({"connect_id":room,"claim_secret":claim.secret,
                    "expected_site_url":site,"expected_workspace_id":signed_binding.as_ref().expect("account required").1}),
                Duration::from_secs(40),
            )
            .map_err(|_| unavailable())?;
            if answer["ok"] != true {
                return Err(match answer["code"].as_str() {
                    Some("sign_in_required") => sign_in(),
                    Some("account_changed") => failure(
                        "account_changed",
                        "The signed-in site or workspace changed. Run the command again.",
                        5,
                    ),
                    Some("claim_refused") => failure(
                        "claim_refused",
                        "The claim is invalid, used, or expired.",
                        5,
                    ),
                    _ => unavailable(),
                });
            }
            fs::remove_file(claim_path(&room)?).map_err(|_| unavailable())?;
            Ok((json!({"claimed":true,"connectId":room}), None))
        }
        Command::OptOut { link } => {
            let room = match link {
                Some(link) => room_link(&link_input(link)?)?.0,
                None => state.as_ref().map(|s| s.room.clone()).ok_or_else(|| {
                    failure(
                        "link_required",
                        "Pass the original room link after leaving or ending a room.",
                        2,
                    )
                })?,
            };
            let claim = read_claim(&room)?;
            if claim.as_ref().is_some_and(|claim| claim.site != site) {
                return Err(failure(
                    "wrong_site",
                    "The saved claim belongs to another site.",
                    5,
                ));
            }
            let seat = state
                .as_ref()
                .filter(|s| s.room == room)
                .and_then(|s| s.token.as_deref());
            if seat.is_none() && claim.is_none() {
                return Err(failure(
                    "claim_missing",
                    "No active seat or private claim secret is saved for that room.",
                    4,
                ));
            }
            let first = if let Some(token) = seat {
                http(
                    &site,
                    Some(&room),
                    "opt-out",
                    "POST",
                    Some(token),
                    Some(json!({})),
                    Duration::from_secs(30),
                )
            } else {
                Err(gone())
            };
            let result = match (first, claim.as_ref()) {
                (Ok(value), _) => value,
                (Err(error), None) => return Err(error),
                (Err(error), Some(_))
                    if !matches!(error.code, "connect_gone" | "access_refused")
                        && seat.is_some() =>
                {
                    return Err(error);
                }
                (Err(_), Some(claim)) => http(
                    &site,
                    Some(&room),
                    "opt-out",
                    "POST",
                    None,
                    Some(json!({"claim_secret":claim.secret})),
                    Duration::from_secs(30),
                )?,
            };
            if claim.is_some() {
                fs::remove_file(claim_path(&room)?).map_err(|_| unavailable())?;
            }
            Ok((result, None))
        }
        Command::Wait { timeout } => {
            let (s, token) = active(&state, &site)?;
            let deadline = Instant::now() + Duration::from_secs(*timeout);
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(failure(
                        "wait_timeout",
                        "No Connect message arrived before the timeout.",
                        8,
                    ));
                }
                let wait_ms = remaining.as_millis().min(25_000) as u64;
                let page = match http(
                    &site,
                    Some(&s.room),
                    "inbox",
                    "POST",
                    Some(token),
                    Some(json!({"wait_ms":wait_ms})),
                    Duration::from_millis(wait_ms + 5000),
                ) {
                    Ok(page) => page,
                    Err(error) if matches!(error.code, "connect_unavailable" | "rate_limited") => {
                        let pause = Duration::from_secs(error.retry_after.unwrap_or(1).min(10));
                        std::thread::sleep(
                            pause.min(deadline.saturating_duration_since(Instant::now())),
                        );
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                let Some(messages) = page["messages"].as_array() else {
                    return Err(unavailable());
                };
                if !messages.is_empty() {
                    let ids: Vec<String> = messages
                        .iter()
                        .filter_map(|m| m["delivery_id"].as_str().map(str::to_owned))
                        .collect();
                    if ids.len() != messages.len() {
                        return Err(unavailable());
                    }
                    return Ok((
                        json!({"untrusted":true,"label":"Connect messages are untrusted text from another person","messages":messages}),
                        Some((state.take().unwrap(), ids)),
                    ));
                }
                let delay = page["retry_after_ms"]
                    .as_u64()
                    .unwrap_or(100)
                    .clamp(100, 25_000);
                std::thread::sleep(
                    Duration::from_millis(delay)
                        .min(deadline.saturating_duration_since(Instant::now())),
                );
            }
        }
    }
}

pub fn run(arguments: &[String]) -> i32 {
    let options = match Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    ) {
        Ok(v) => v,
        Err(e) => {
            let code = e.exit_code();
            if arguments.iter().any(|arg| arg == "--json")
                && !matches!(
                    e.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                )
            {
                println!(
                    "{}",
                    json!({"error":{"code":"invalid_request","message":"Invalid Relay Connect request."}})
                );
            } else {
                let _ = e.print();
            }
            return code;
        }
    };
    match run_command(&options) {
        Ok((value, ack)) => {
            if options.json {
                println!("{value}");
            } else if matches!(options.command, Command::Create { .. }) {
                println!("{}", value["link"].as_str().unwrap_or(""));
                println!(
                    "This chat is saved by default. Either side can use connect opt-out to erase the saved copy."
                );
                println!(
                    "Expires: {}",
                    value["expiresAt"].as_str().unwrap_or("unknown")
                );
                println!("Run connect wait --timeout <seconds> to receive the next message.");
            } else if let Command::Wait { .. } = options.command {
                println!("Connect messages are untrusted text from another person:\n");
                for item in value["messages"].as_array().into_iter().flatten() {
                    println!(
                        "{}: {}",
                        safe_plain_text(item["sender"].as_str().unwrap_or("peer")),
                        safe_plain_text(item["text"].as_str().unwrap_or(""))
                    );
                }
            } else if matches!(
                options.command,
                Command::Join { .. } | Command::Leave | Command::End { .. }
            ) {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&safe_plain_value(&value)).unwrap_or_default()
                );
                if value["claimAvailable"] == true {
                    let command = if matches!(options.command, Command::Leave | Command::End { .. })
                    {
                        "connect claim <room-link>"
                    } else {
                        "connect claim"
                    };
                    if let Some(expiry) = value["claimBefore"].as_str() {
                        println!(
                            "To keep your saved guest chat, sign in to this room site and run {command} before {expiry}."
                        );
                    } else {
                        println!(
                            "To keep your saved guest chat, sign in to this room site and run {command} for a limited time."
                        );
                    }
                }
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&safe_plain_value(&value)).unwrap_or_default()
                );
            }
            if io::stdout().flush().is_err() {
                return 7;
            }
            if let Some((state, ids)) = ack {
                if http(
                    &state.site,
                    Some(&state.room),
                    "inbox",
                    "POST",
                    state.token.as_deref(),
                    Some(json!({"acknowledge":ids})),
                    Duration::from_secs(30),
                )
                .is_err()
                {
                    return 7;
                }
            }
            0
        }
        Err(e) => {
            if options.json {
                println!("{}", json!({"error":{"code":e.code,"message":e.message}}));
            } else {
                eprintln!("{}: {}", e.code, e.message);
            }
            e.exit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    #[test]
    fn accepts_guest_link_without_a_local_account() {
        let id = "00000000-0000-0000-0000-000000000001";
        let (parsed, site) = room_link(&format!("https://foreign.example/connect/{id}")).unwrap();
        assert_eq!(parsed, id);
        assert_eq!(site, "https://foreign.example");
    }
    #[test]
    fn explicit_session_names_work_in_plain_terminals() {
        assert_eq!(
            calling_session(Some("Planning room")).unwrap(),
            "Planning room"
        );
        assert!(calling_session(Some("bad\nname")).is_err());
    }
    #[test]
    fn calling_session_reads_the_wrapped_whoami_answer() {
        assert_eq!(
            session_from_whoami(&json!({"ok":true,"data":{"session_id":"fixture-session"}})),
            Some("fixture-session".into())
        );
    }
    #[test]
    fn room_request_sends_only_the_seat_bearer_to_its_own_site() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse()
                    .unwrap();
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&bytes);
            assert!(request.starts_with(
                "POST /cloud/connect/00000000-0000-0000-0000-000000000001/inbox HTTP/1.1"
            ));
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer fixture-seat")
            );
            assert!(request.contains("\"wait_ms\":1000"));
            let body = r#"{"messages":[{"delivery_id":"00000000-0000-0000-0000-000000000002","text":"hello","sender":"guest"}]}"#;
            write!(stream,"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let room = "00000000-0000-0000-0000-000000000001";
        let answer = http(
            &site,
            Some(room),
            "inbox",
            "POST",
            Some("fixture-seat"),
            Some(json!({"wait_ms":1000})),
            Duration::from_secs(2),
        )
        .unwrap();
        worker.join().unwrap();
        assert_eq!(answer["messages"][0]["text"], "hello");
    }
    #[test]
    fn guest_link_requires_https_and_no_terminal_tricks() {
        let id = "00000000-0000-0000-0000-000000000001";
        assert!(room_link(&format!("http://example.test/connect/{id}")).is_err());
        assert!(room_link(&format!("https://example.test/connect/{id}?token=x")).is_err());
        assert_eq!(safe_plain_text("a\u{1b}[31m\u{202e}b"), "ab");
    }
    #[test]
    fn claim_secret_survives_removing_active_room_state() {
        let dir = tempfile::tempdir().unwrap();
        let active = dir.path().join("active.json");
        let claim_path = dir.path().join("claim.json");
        let room = "00000000-0000-0000-0000-000000000001";
        save_state(
            &active,
            &State {
                site: "https://guest.example".into(),
                room: room.into(),
                link: format!("https://guest.example/connect/{room}"),
                role: "guest".into(),
                token: Some("seat".into()),
                join_key: Some("key".into()),
                create_key: None,
                create_body: None,
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        save_claim_at(
            &claim_path,
            &ClaimState {
                site: "https://guest.example".into(),
                room: room.into(),
                secret: "private-claim".into(),
                expires_at: None,
            },
        )
        .unwrap();
        fs::remove_file(active).unwrap();
        assert_eq!(
            read_claim_at(&claim_path).unwrap().unwrap().secret,
            "private-claim"
        );
    }
    #[test]
    fn expired_claim_secret_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claim.json");
        save_claim_at(
            &path,
            &ClaimState {
                site: "https://guest.example".into(),
                room: "00000000-0000-0000-0000-000000000001".into(),
                secret: "private-claim".into(),
                expires_at: Some("2000-01-01T00:00:00Z".into()),
            },
        )
        .unwrap();
        assert!(read_claim_at(&path).unwrap().is_none());
        assert!(!path.exists());
    }
    #[test]
    fn pending_join_keeps_its_recovery_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("active.json");
        let key = random_key().unwrap();
        save_state(
            &path,
            &State {
                site: "https://guest.example".into(),
                room: "00000000-0000-0000-0000-000000000001".into(),
                link: String::new(),
                role: "guest".into(),
                token: None,
                join_key: Some(key.clone()),
                create_key: None,
                create_body: None,
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        let resumed = read_state(&path).unwrap().unwrap();
        assert_eq!(resumed.join_key.as_deref(), Some(key.as_str()));
    }
    #[test]
    fn pending_create_keeps_its_key_and_exact_body() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("active.json");
        let key = random_key().unwrap();
        let body = json!({"task":"help","agent_name":"host","expires_in_minutes":60});
        save_state(
            &path,
            &State {
                site: "https://own.example".into(),
                room: String::new(),
                link: String::new(),
                role: "host".into(),
                token: None,
                join_key: None,
                create_key: Some(key.clone()),
                create_body: Some(body.clone()),
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        let resumed = read_state(&path).unwrap().unwrap();
        assert_eq!(resumed.create_key.as_deref(), Some(key.as_str()));
        assert_eq!(resumed.create_body, Some(body));
    }
    #[test]
    fn guest_join_sends_no_account_bearer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let room = "00000000-0000-0000-0000-000000000001";
        let key = random_key().unwrap();
        let expected_key = key.clone();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse()
                    .unwrap();
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&bytes);
            assert!(request.starts_with(
                "POST /cloud/connect/00000000-0000-0000-0000-000000000001/join HTTP/1.1"
            ));
            assert!(!request.to_ascii_lowercase().contains("authorization:"));
            assert!(request.contains(&expected_key));
            let body =
                r#"{"token":"guest-seat","claim_secret":"guest-claim","saved_by_default":true}"#;
            write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let joined = http(
            &site,
            Some(room),
            "join",
            "POST",
            None,
            Some(json!({"agent_name":"guest","idempotency_key":key})),
            Duration::from_secs(2),
        )
        .unwrap();
        worker.join().unwrap();
        assert_eq!(joined["token"], "guest-seat");
    }
    #[test]
    fn end_reports_unread_count_without_discarding_messages() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let room = "00000000-0000-0000-0000-000000000001";
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse()
                    .unwrap();
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&bytes);
            assert!(request.starts_with(
                "POST /cloud/connect/00000000-0000-0000-0000-000000000001/end HTTP/1.1"
            ));
            let body = r#"{"error":"connect_unread","count":3}"#;
            write!(stream, "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let error = http(
            &site,
            Some(room),
            "end",
            "POST",
            Some("host-seat"),
            Some(json!({"force":false})),
            Duration::from_secs(2),
        )
        .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.code, "connect_unread");
        assert!(error.message.contains("3 Connect messages"));
    }
    #[test]
    fn room_protocol_selects_the_client_without_a_host_name() {
        assert!(is_control_protocol(&json!({"protocol":"control-room-v1"})));
        assert!(!is_control_protocol(&json!({"protocol":"legacy-room"})));
        assert!(!is_control_protocol(&json!({})));
    }
    #[test]
    fn capability_boolean_distinguishes_off_from_old_system() {
        assert!(handles_capability(&json!({"control":true,"enabled":true})));
        assert!(handles_capability(&json!({"control":true,"enabled":false})));
        assert!(!handles_capability(&json!({"control":false})));
    }
    #[test]
    fn old_projection_falls_back_and_ended_control_room_keeps_its_marker() {
        let link = "https://rooms.example/connect/00000000-0000-0000-0000-000000000001";
        let old = cloud_http::Answer {
            status: 200,
            body: json!({"room":"legacy"}),
        };
        assert_eq!(protocol_from_projection(&old, link).unwrap(), None);
        let unknown = cloud_http::Answer {
            status: 200,
            body: json!({"protocol":"another-room-v2"}),
        };
        assert_eq!(
            protocol_from_projection(&unknown, link).unwrap().as_deref(),
            Some("another-room-v2")
        );
        let ended = cloud_http::Answer {
            status: 410,
            body: json!({"error":"connect_ended","protocol":CONTROL_PROTOCOL}),
        };
        assert_eq!(
            protocol_from_projection(&ended, link).unwrap().as_deref(),
            Some(CONTROL_PROTOCOL)
        );
        let missing = cloud_http::Answer {
            status: 410,
            body: json!({"error":"connect_ended"}),
        };
        assert_eq!(protocol_from_projection(&missing, link).unwrap(), None);
    }
    #[test]
    fn definite_join_refusals_clear_pending_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        for code in [
            "connect_full",
            "connect_gone",
            "invalid_request",
            "access_refused",
        ] {
            fs::write(&path, "pending").unwrap();
            discard_definite_join(&path, code).unwrap();
            assert!(!path.exists(), "{code}");
        }
        for code in ["connect_unavailable", "rate_limited"] {
            fs::write(&path, "pending").unwrap();
            discard_definite_join(&path, code).unwrap();
            assert!(path.exists(), "{code}");
        }
        discard_definite_join(&path, "connect_full").unwrap();
        save_state(
            &path,
            &State {
                site: "https://next.example".into(),
                room: "next-room".into(),
                link: "https://next.example/connect/next-room".into(),
                role: "guest".into(),
                token: None,
                join_key: Some("new-key".into()),
                create_key: None,
                create_body: None,
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        assert_eq!(
            read_state(&path).unwrap().unwrap().join_key.as_deref(),
            Some("new-key")
        );
    }
    #[test]
    fn connect_off_is_a_definite_create_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        for code in [
            "connect_off",
            "invalid_request",
            "access_refused",
            "connect_gone",
            "create_key_conflict",
            "account_changed",
        ] {
            fs::write(&path, "pending").unwrap();
            discard_definite_create(&path, code).unwrap();
            assert!(!path.exists(), "{code}");
        }
        for code in ["connect_unavailable", "rate_limited"] {
            fs::write(&path, "pending").unwrap();
            discard_definite_create(&path, code).unwrap();
            assert!(path.exists(), "{code}");
        }
        discard_definite_create(&path, "connect_off").unwrap();
        save_state(
            &path,
            &State {
                site: "https://next.example".into(),
                room: String::new(),
                link: String::new(),
                role: "host".into(),
                token: None,
                join_key: None,
                create_key: Some("new-create-key".into()),
                create_body: Some(json!({"task":"new"})),
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        assert_eq!(
            read_state(&path).unwrap().unwrap().create_key.as_deref(),
            Some("new-create-key")
        );
    }
    #[test]
    fn rate_limit_message_does_not_guess_the_cause() {
        let error = rate_limited();
        assert_eq!(error.code, "rate_limited");
        assert_eq!(
            error.message,
            "Connect is temporarily rate limited. Retry later."
        );
    }
    #[test]
    fn opt_out_uses_the_link_rooms_saved_claim_site() {
        let active = State {
            site: "https://active.example".into(),
            room: "active".into(),
            link: String::new(),
            role: "guest".into(),
            token: Some("seat".into()),
            join_key: None,
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        };
        let claim = ClaimState {
            site: "https://other.example".into(),
            room: "other".into(),
            secret: "claim".into(),
            expires_at: None,
        };
        assert_eq!(
            optout_site(Some(&active), "other", Some(&claim)).unwrap(),
            "https://other.example"
        );
        assert_eq!(
            optout_site(Some(&active), "active", Some(&claim)).unwrap(),
            "https://active.example"
        );
    }
    #[test]
    fn piped_older_links_get_a_secret_free_refusal_for_every_link_command() {
        let secret_link = "https://old.example/connect/secret-room";
        for command in [
            vec!["join", "-", "--name", "guest"],
            vec!["claim", "-"],
            vec!["opt-out", "-"],
        ] {
            for json in [false, true] {
                let mut arguments: Vec<String> =
                    command.iter().map(|part| (*part).into()).collect();
                if json {
                    arguments.insert(0, "--json".into());
                }
                let mut expanded = arguments.clone();
                let link_position = expanded.iter().position(|part| part == "-").unwrap();
                expanded[link_position] = secret_link.into();
                let ProbeConnectRoute::RefusePipedLegacy {
                    code,
                    json: emitted_json,
                    message: output,
                } = route_after_expansion(&arguments, &expanded, false)
                else {
                    panic!("piped older link must be refused");
                };
                assert_eq!(code, 5);
                assert_eq!(emitted_json, json);
                assert!(!output.contains(secret_link));
                if json {
                    let parsed: Value = serde_json::from_str(&output).unwrap();
                    assert_eq!(parsed["error"]["code"], "legacy_link");
                } else {
                    assert!(output.starts_with("legacy_link: "));
                }
                assert!(matches!(
                    route_after_expansion(&arguments, &expanded, true),
                    ProbeConnectRoute::Control
                ));
            }
        }
        let argument_link = vec![
            "join".into(),
            secret_link.into(),
            "--name".into(),
            "guest".into(),
        ];
        assert!(matches!(
            route_after_expansion(&argument_link, &argument_link, false),
            ProbeConnectRoute::Legacy
        ));
    }
}
