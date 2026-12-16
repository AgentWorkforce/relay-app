//! Control-backed Connect for a signed-in, self-hosted Desktop installation.
//! Room bearers and join recovery keys stay in a private per-session file.

use crate::connect_http;

use agent_relay_node::{
    platform,
    relay::{cli, cloud_http, paths},
};
use clap::{Parser, Subcommand};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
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
    /// Select an exact room when this session has more than one.
    #[arg(long, global = true)]
    room: Option<String>,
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
    /// Discard only a pending local create or join after an uncertain answer.
    Discard {
        /// Confirm that an unobserved room may remain on the server.
        #[arg(long)]
        force: bool,
    },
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

#[derive(Clone, Serialize, Deserialize)]
struct ClaimState {
    site: String,
    room: String,
    #[serde(default)]
    link: Option<String>,
    secret: String,
    expires_at: Option<String>,
}

#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: String,
    exit: i32,
    retry_after: Option<u64>,
    seat_fingerprint: Option<[u8; 32]>,
}
fn failure(code: &'static str, message: &'static str, exit: i32) -> Failure {
    Failure {
        code,
        message: message.into(),
        exit,
        retry_after: None,
        seat_fingerprint: None,
    }
}
fn unavailable() -> Failure {
    failure(
        "connect_unavailable",
        "Relay Connect is unavailable. Retry later.",
        7,
    )
}
fn send_failure(error: Failure) -> Failure {
    if error.code == "connect_unavailable" {
        return failure(
            "send_uncertain",
            "The send outcome is uncertain. Do not repeat this text automatically; check the room or ask the recipient before trying again.",
            7,
        );
    }
    error
}
fn extend_failure(error: Failure) -> Failure {
    if error.code == "connect_unavailable" {
        return failure(
            "extend_uncertain",
            "The extension outcome is uncertain. Check the room expiry before extending again.",
            7,
        );
    }
    error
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

fn unknown_room() -> Failure {
    failure(
        "unknown_room",
        "That room ID does not match a saved open Connect room. Nothing was sent.",
        5,
    )
}

const CONTROL_PROTOCOL: &str = "control-room-v1";

fn is_control_protocol(projection: &Value) -> bool {
    projection["protocol"].as_str() == Some(CONTROL_PROTOCOL)
}

fn link_protocol(link: &str) -> Result<Option<String>, Failure> {
    let (room, site) = link_parts(link)?;
    // Older rooms use an opaque invite token rather than a UUID. This
    // published Control protocol only issues UUID room IDs.
    if !room_id(&room) {
        return Ok(None);
    }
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

fn legacy_id(id: &str) -> bool {
    (32..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn legacy_link_or_id(input: &str) -> bool {
    if legacy_id(input) {
        return true;
    }
    let Ok(url) = url::Url::parse(input) else {
        return false;
    };
    if url.scheme() != "https"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(path) = url.path().strip_prefix("/connect/") else {
        return false;
    };
    if let Some(id) = path.strip_suffix("/join") {
        return legacy_id(id);
    }
    legacy_id(path) && !room_id(path)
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
    if answer.status == 429 {
        return Err(rate_limited());
    }
    if answer.status >= 500 || (300..400).contains(&answer.status) {
        return Err(unavailable());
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
    answer["control"] == true
}

/// Select by a saved seat or the server's explicit room protocol.
pub fn handles(arguments: &[String]) -> bool {
    let parsed = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    );
    if let Ok(options) = parsed {
        if matches!(options.command, Command::Discard { .. }) {
            return true;
        }
        if options.room.is_some() && !is_room_command(&options.command) {
            return true;
        }
        if let Command::Join { link, .. } = &options.command {
            if link == "-" {
                return true;
            } else {
                if let Ok((room, _)) = room_link(link) {
                    if let Some(state) = saved_state_for(&options) {
                        if state.room == room {
                            return true;
                        }
                    }
                }
                return handles_link(link);
            }
        }
        if let Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } =
            &options.command
        {
            if link == "-" {
                return true;
            }
            if let Ok((room, _)) = room_link(link) {
                if !matches!(read_claim_for_link(&room, link), Ok(None)) {
                    return true;
                }
            }
            return handles_link(link);
        }
        if matches!(
            options.command,
            Command::Claim { .. } | Command::OptOut { .. }
        ) {
            return true;
        }
        if matches!(&options.command, Command::Create { .. }) {
            match saved_state_result(&options) {
                Ok(Some(_)) => return true,
                Err(error) if error.code == "unsafe_state" => return true,
                _ => {}
            }
        }
        if is_room_command(&options.command) {
            let state = match saved_state_result(&options) {
                Ok(state) => state,
                Err(error) if error.code == "unsafe_state" => return true,
                Err(_) => None,
            };
            if state.is_none() && options.room.is_none() {
                return matches!(&options.command, Command::Wait { .. });
            }
            let Ok(session) = calling_session(options.session.as_deref()) else {
                return true;
            };
            let selection = older_room_for_session(&session).and_then(|old| {
                choose_room(
                    state.as_ref(),
                    &old,
                    options.room.as_deref(),
                    &room_action(&options),
                )
            });
            return !matches!(selection, Ok(RoomRoute::Legacy));
        }
        let capability = cli::call(
            options.socket.as_deref(),
            "connect.capabilities",
            json!({}),
            Duration::from_secs(7),
        )
        .ok();
        return capability.as_ref().is_some_and(handles_capability);
    }
    arguments
        .iter()
        .any(|part| matches!(part.as_str(), "--help" | "-h"))
}

fn is_room_command(command: &Command) -> bool {
    matches!(
        command,
        Command::Send { .. }
            | Command::Status
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Wait { .. }
    )
}

fn handles_link(link: &str) -> bool {
    if legacy_link_or_id(link) {
        return false;
    }
    match link_protocol(link) {
        Ok(protocol) => protocol.as_deref() == Some(CONTROL_PROTOCOL),
        Err(error) if error.code == "invalid_request" => false,
        // A network or server error is not evidence that the room is old.
        Err(_) => true,
    }
}

fn saved_state_for(options: &Options) -> Option<State> {
    saved_state_result(options).ok().flatten()
}

fn saved_state_result(options: &Options) -> Result<Option<State>, Failure> {
    let session = calling_session(options.session.as_deref())?;
    let path = state_path(&session)?;
    read_state(&path)
}

#[derive(Default, Debug, PartialEq, Eq)]
struct OlderRooms {
    ids: Vec<String>,
    pending: bool,
}

impl OlderRooms {
    fn add(&mut self, id: &str) {
        if !self.ids.iter().any(|known| known == id) {
            self.ids.push(id.to_owned());
        }
    }
    fn merge(&mut self, other: OlderRooms) {
        for id in other.ids {
            self.add(&id);
        }
        self.pending |= other.pending;
    }
    fn is_empty(&self) -> bool {
        self.ids.is_empty() && !self.pending
    }
}

fn old_state_unreadable() -> Failure {
    failure(
        "old_room_unreadable",
        "Could not verify the older Connect room. Nothing was sent; retry after the older room state is available.",
        5,
    )
}

fn old_room_ended(row: &Value, id: &str) -> bool {
    let site = match row["cloud_site"].as_str() {
        Some(site) => site,
        None => agent_relay_node::relay::links::built_in_site_url(),
    };
    let Ok(parsed) = url::Url::parse(site) else {
        return false;
    };
    let url = format!(
        "{}/connect/{id}.json",
        parsed.origin().ascii_serialization()
    );
    let Ok(answer) = connect_http::send_blocking(
        "GET",
        &url,
        None,
        None,
        Duration::from_secs(2),
        connect_http::MAX_PROJECTION,
    ) else {
        return false;
    };
    answer.status == 410
        && matches!(
            answer.body["error"]["code"]
                .as_str()
                .or_else(|| answer.body["error"].as_str()),
            Some("connect_ended" | "connect_expired" | "connect_not_found")
        )
}

/// Older Connect keeps its own private local room store. Only this caller's
/// unexpired memberships and join attempts can affect room selection.
fn older_room_in(data_dir: &Path, session: &str) -> Result<OlderRooms, Failure> {
    let path = data_dir.join("connect-sessions.json");
    if !path.exists() {
        return Ok(OlderRooms::default());
    }
    let meta = fs::symlink_metadata(&path).map_err(|_| old_state_unreadable())?;
    if !meta.is_file()
        || meta.len() > 4 * 1024 * 1024
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(old_state_unreadable());
    }
    let value: Value = serde_json::from_slice(&fs::read(path).map_err(|_| old_state_unreadable())?)
        .map_err(|_| old_state_unreadable())?;
    if value["version"] != 1 {
        return Err(old_state_unreadable());
    }
    let rows = value["sessions"]
        .as_array()
        .ok_or_else(old_state_unreadable)?;
    let mut found = OlderRooms::default();
    for row in rows.iter().filter(|row| row["target"]["id"] == session) {
        let id = row["connect_id"]
            .as_str()
            .ok_or_else(old_state_unreadable)?;
        let expiry = row["expires_at"]
            .as_str()
            .ok_or_else(old_state_unreadable)?;
        let expires =
            chrono::DateTime::parse_from_rfc3339(expiry).map_err(|_| old_state_unreadable())?;
        if expires <= chrono::Utc::now() {
            continue;
        }
        if !legacy_id(id) && !room_id(id) {
            return Err(old_state_unreadable());
        }
        if old_room_ended(row, id) {
            continue;
        }
        found.add(id);
    }
    found.pending = value["join_attempts"].as_object().is_some_and(|rows| {
        rows.iter().any(|(key, row)| {
            key.split_once(':').is_some_and(|(_, id)| id == session)
                && row["expires_at_ms"]
                    .as_i64()
                    .is_some_and(|expires| expires > chrono::Utc::now().timestamp_millis())
        })
    });
    Ok(found)
}

fn socket_is_same_session(identity: &Value, session: &str) -> bool {
    identity["data"]["session_id"].as_str() == Some(session)
}

#[cfg(not(windows))]
fn old_socket_absent(socket: &Path) -> bool {
    !socket.exists()
}

#[cfg(windows)]
fn old_socket_absent(socket: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_FILE_NOT_FOUND};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    let path: Vec<u16> = socket
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let present = unsafe { WaitNamedPipeW(path.as_ptr(), 0) };
    present == 0 && unsafe { GetLastError() } == ERROR_FILE_NOT_FOUND
}

fn old_socket_reply(
    socket: &Path,
    path: &str,
    timeout: Duration,
) -> Result<Option<(u16, Vec<u8>)>, Failure> {
    match cli::socket_response_with_headers(socket, "GET", path, &[], timeout, &[]) {
        Ok(answer) => Ok(Some(answer)),
        Err(_) if old_socket_absent(socket) => Ok(None),
        Err(_) => Err(old_state_unreadable()),
    }
}

fn older_room_on_socket(socket: &Path, session: &str) -> Result<Option<OlderRooms>, Failure> {
    let Some((200, identity)) = old_socket_reply(socket, "/whoami", Duration::from_secs(2))? else {
        return Ok(None);
    };
    let identity: Value = serde_json::from_slice(&identity).map_err(|_| old_state_unreadable())?;
    if !socket_is_same_session(&identity, session) {
        return Ok(None);
    }
    let Some((200, bytes)) =
        old_socket_reply(socket, "/connect/local-state", Duration::from_secs(2))?
    else {
        return Ok(None);
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
    if value["ok"] != true {
        return Ok(None);
    }
    if value["data"]["active"] != true {
        return Ok(Some(OlderRooms::default()));
    }
    let mut found = OlderRooms::default();
    match old_socket_reply(socket, "/connect/status", Duration::from_secs(3))? {
        Some((200, bytes)) => {
            let status: Value =
                serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
            let id = status["data"]["connect_id"]
                .as_str()
                .ok_or_else(old_state_unreadable)?;
            if !legacy_id(id) && !room_id(id) {
                return Err(old_state_unreadable());
            }
            let expiry = status["data"]["expires_at"]
                .as_str()
                .ok_or_else(old_state_unreadable)?;
            let expires =
                chrono::DateTime::parse_from_rfc3339(expiry).map_err(|_| old_state_unreadable())?;
            if expires > chrono::Utc::now() {
                found.add(id);
            }
        }
        Some((code, bytes)) if code == 404 || code == 410 => {
            let status: Value =
                serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
            let error = status["error"]["code"].as_str();
            if !matches!(
                error,
                Some("connect_ended" | "connect_expired" | "connect_not_found")
            ) {
                found.pending = true;
            }
        }
        _ => found.pending = true,
    }
    Ok(Some(found))
}

fn older_room_for_session(session: &str) -> Result<OlderRooms, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let env = |key: &str| std::env::var(key).ok();
    // A custom desktop data directory still advertises its current socket.
    // Ask both the desktop and the older private core before looking at the
    // ordinary on-disk locations.
    let mut found = OlderRooms::default();
    if let Ok(socket) =
        cli::pointed_socket(&home, &agent_relay_node::relay::outbound::Build::Production)
    {
        if let Some(rooms) = older_room_on_socket(&socket, session)? {
            found.merge(rooms);
        }
    }
    let private = home.join(".agentworkforce/connect-cli/com.agentrelay.desktop.connect");
    let private_socket = agent_relay_node::relay::outbound::default_socket(
        &env,
        &private,
        agent_relay_node::relay::peer::current_uid(),
    );
    if let Some(rooms) = older_room_on_socket(&private_socket, session)? {
        found.merge(rooms);
    }
    let desktop = agent_relay_node::relay::app_store::default_data_dir(&env, &home);
    found.merge(older_room_in(&desktop, session)?);
    found.merge(older_room_in(&private, session)?);
    Ok(found)
}

#[derive(Debug, PartialEq, Eq)]
enum RoomRoute {
    Control,
    Legacy,
}

fn command_arg(value: &str) -> String {
    let value = safe_plain_text(value);
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/:-".contains(&b))
    {
        return value;
    }
    #[cfg(windows)]
    {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn room_action(options: &Options) -> String {
    let mut command = String::new();
    if options.json {
        command.push_str("--json ");
    }
    if let Some(session) = &options.session {
        command.push_str(&format!("--session {} ", command_arg(session)));
    }
    if let Some(socket) = &options.socket {
        command.push_str(&format!(
            "--socket {} ",
            command_arg(&socket.to_string_lossy())
        ));
    }
    match &options.command {
        Command::Send { to } => {
            command.push_str("send");
            if let Some(to) = to {
                command.push_str(&format!(" --to {}", command_arg(to)));
            }
        }
        Command::Status => command.push_str("status"),
        Command::Leave => command.push_str("leave"),
        Command::End { force } => {
            command.push_str("end");
            if *force {
                command.push_str(" --force");
            }
        }
        Command::Extend { minutes } => command.push_str(&format!("extend --minutes {minutes}")),
        Command::Wait { timeout } => command.push_str(&format!("wait --timeout {timeout}")),
        _ => command.push_str("status"),
    }
    command
}

fn choose_room(
    state: Option<&State>,
    old: &OlderRooms,
    requested: Option<&str>,
    action: &str,
) -> Result<RoomRoute, Failure> {
    if let Some(requested) = requested {
        let control_match = state.is_some_and(|state| state.room == requested);
        let old_match = old.ids.iter().any(|id| id == requested);
        return match (control_match, old_match) {
            (true, false) => Ok(RoomRoute::Control),
            (false, true) if old.ids.len() == 1 && !old.pending => Ok(RoomRoute::Legacy),
            (false, true) => Err(failure(
                "old_room_ambiguous",
                "The older Connect client has more than one possible room or a pending join, so its recipient cannot be verified. Nothing was sent.",
                5,
            )),
            _ => Err(unknown_room()),
        };
    }
    let Some(state) = state else {
        return Ok(RoomRoute::Legacy);
    };
    if old.is_empty() {
        return Ok(RoomRoute::Control);
    }
    let mut message = format!("This session has Control room {}", state.room);
    for id in &old.ids {
        message.push_str(&format!(" and older room {id}"));
    }
    if old.pending {
        message.push_str(" and a pending older join");
    }
    message.push_str(&format!(
        ". Nothing was sent. Repeat: agent-relay-probe connect --room {} {action}",
        state.room
    ));
    if old.ids.len() == 1 && !old.pending {
        message.push_str(&format!(
            " or agent-relay-probe connect --room {} {action}",
            old.ids[0]
        ));
    }
    message.push('.');
    Err(Failure {
        code: "ambiguous_room",
        message,
        exit: 5,
        retry_after: None,
        seat_fingerprint: None,
    })
}

fn require_room_selection(
    options: &Options,
    session: &str,
    state: &Option<State>,
) -> Result<(), Failure> {
    require_room_selection_with(options, session, state, older_room_for_session)
}

fn require_room_selection_with(
    options: &Options,
    session: &str,
    state: &Option<State>,
    older_room: impl FnOnce(&str) -> Result<OlderRooms, Failure>,
) -> Result<(), Failure> {
    if !matches!(
        &options.command,
        Command::Send { .. }
            | Command::Status
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Wait { .. }
    ) {
        return Ok(());
    }
    if state.is_none() && options.room.is_none() {
        return Ok(());
    }
    let old = match older_room(session) {
        Ok(old) => old,
        Err(_) if matches!(&options.command, Command::Status) => return Ok(()),
        Err(error) => return Err(error),
    };
    match choose_room(
        state.as_ref(),
        &old,
        options.room.as_deref(),
        &room_action(options),
    )? {
        RoomRoute::Control => Ok(()),
        RoomRoute::Legacy => Err(unknown_room()),
    }
}

fn seat_fingerprint(site: &str, room: &str, token: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(site.as_bytes());
    hash.update([0]);
    hash.update(room.as_bytes());
    hash.update([0]);
    hash.update(token.as_bytes());
    hash.finalize().into()
}

fn clear_current_seat(options: &Options, expected: Option<[u8; 32]>) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    let Ok(session) = calling_session(options.session.as_deref()) else {
        return false;
    };
    let Ok(path) = state_path(&session) else {
        return false;
    };
    let Ok(_lock) = session_lock(&path) else {
        return false;
    };
    clear_matching_seat_at(&path, expected)
}
fn clear_matching_seat_at(path: &Path, expected: [u8; 32]) -> bool {
    let Ok(Some(state)) = read_state(&path) else {
        return false;
    };
    let Some(token) = state.token.as_deref() else {
        return false;
    };
    if seat_fingerprint(&state.site, &state.room, token) != expected {
        return false;
    }
    clear_ended_state_at(&path).is_ok()
}

fn clear_ended_state_at(path: &Path) -> Result<(), Failure> {
    if read_state(path)?.is_some() {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

fn seat_could_use_command(command: &Command, role: &str) -> bool {
    match command {
        Command::Status | Command::Send { .. } | Command::Wait { .. } => true,
        Command::Leave => role == "guest",
        Command::End { .. } | Command::Extend { .. } => role == "host",
        _ => false,
    }
}

fn clear_removed_seat(options: &Options, expected: Option<[u8; 32]>) -> bool {
    let Ok(session) = calling_session(options.session.as_deref()) else {
        return false;
    };
    let Ok(path) = state_path(&session) else {
        return false;
    };
    let Ok(Some(state)) = read_state(&path) else {
        return false;
    };
    if !seat_could_use_command(&options.command, &state.role) {
        return false;
    }
    clear_current_seat(options, expected)
}

fn status_with_known_room(
    state: &State,
    older_unknown: bool,
    answer: Result<Value, Failure>,
) -> Result<Value, Failure> {
    let mut current = match answer {
        Ok(current) => current,
        Err(error) if older_unknown && error.code == "connect_unavailable" => {
            json!({"connectId":state.room,"role":state.role,"expiresAt":state.expires_at,
                "controlRoomState":"unavailable"})
        }
        Err(error) => return Err(error),
    };
    if older_unknown {
        current["olderRoom"] = json!({"state":"unavailable",
            "message":"The older Connect room could not be checked."});
    }
    Ok(current)
}

fn disclose_other_rooms(value: &mut Value, older: Result<OlderRooms, Failure>) {
    match older {
        Ok(old) => {
            value["otherOpenRooms"] = json!(old
                .ids
                .iter()
                .map(|id| json!({"kind":"older","id":id}))
                .collect::<Vec<_>>());
            if old.pending {
                value["olderJoinPending"] = json!(true);
            }
        }
        Err(_) => value["olderRoomState"] = json!("unavailable"),
    }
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
fn session_lock(path: &Path) -> Result<File, Failure> {
    let lock = path.with_extension("lock");
    platform::fs::create_private_dir_all(lock.parent().ok_or_else(unavailable)?)
        .map_err(|_| unavailable())?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    let file = platform::fs::no_follow(platform::fs::private(&mut options))
        .open(&lock)
        .map_err(|_| unavailable())?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !meta.is_file()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect lock is not a private file owned by you.",
            5,
        ));
    }
    FileExt::try_lock_exclusive(&file).map_err(|_| {
        failure(
            "connect_busy",
            "Another Connect command is updating this session. Retry shortly.",
            7,
        )
    })?;
    Ok(file)
}
fn updates_local_state(command: &Command) -> bool {
    matches!(
        command,
        Command::Create { .. }
            | Command::Join { .. }
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Claim { .. }
            | Command::OptOut { .. }
            | Command::Discard { .. }
    )
}
fn claim_root() -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    Ok(home.join(".agentworkforce/desktop/control-connect/claims"))
}
fn room_claim_dir(root: &Path, room: &str) -> PathBuf {
    let key = format!("{:x}", Sha256::digest(room.as_bytes()));
    root.join(key)
}
fn claim_path_at(root: &Path, site: &str, room: &str) -> PathBuf {
    let key = format!("{:x}", Sha256::digest(site.as_bytes()));
    room_claim_dir(root, room).join(format!("{key}.json"))
}
fn claim_path(site: &str, room: &str) -> Result<PathBuf, Failure> {
    Ok(claim_path_at(&claim_root()?, site, room))
}
fn legacy_claim_path(room: &str) -> Result<PathBuf, Failure> {
    let key = format!("{:x}", Sha256::digest(room.as_bytes()));
    Ok(claim_root()?.join(format!("{key}.json")))
}
fn save_claim(claim: &ClaimState) -> Result<(), Failure> {
    let path = claim_path(&claim.site, &claim.room)?;
    save_claim_at(&path, claim)?;
    let legacy = legacy_claim_path(&claim.room)?;
    if legacy.exists()
        && read_claim_at(&legacy)?
            .is_some_and(|old| old.site == claim.site && old.room == claim.room)
    {
        fs::remove_file(legacy).map_err(|_| unavailable())?;
    }
    Ok(())
}
fn save_claim_at(path: &Path, claim: &ClaimState) -> Result<(), Failure> {
    platform::fs::write_private(
        &path,
        &serde_json::to_vec(claim).map_err(|_| unavailable())?,
    )
    .map_err(|_| unavailable())
}
fn read_claims_at(root: &Path, room: &str) -> Result<Vec<ClaimState>, Failure> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(root).map_err(|_| unavailable())?;
    if !meta.is_dir()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect claims directory is not private to you.",
            5,
        ));
    }
    let mut claims = Vec::new();
    let legacy = root.join(format!("{:x}.json", Sha256::digest(room.as_bytes())));
    if let Some(claim) = read_claim_at(&legacy)? {
        if claim.room == room {
            claims.push(claim);
        }
    }
    let directory = room_claim_dir(root, room);
    if !directory.exists() {
        return Ok(claims);
    }
    let meta = fs::symlink_metadata(&directory).map_err(|_| unavailable())?;
    if !meta.is_dir()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect room claims directory is not private to you.",
            5,
        ));
    }
    for (index, entry) in fs::read_dir(directory)
        .map_err(|_| unavailable())?
        .enumerate()
    {
        if index >= 128 {
            return Err(failure(
                "claim_unavailable",
                "Too many sites have saved Connect claims for this room.",
                5,
            ));
        }
        let path = entry.map_err(|_| unavailable())?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Some(claim) = read_claim_at(&path)? else {
            continue;
        };
        if claim.room == room {
            claims.push(claim);
        }
    }
    Ok(claims)
}
fn read_claim_selected(
    room: &str,
    site: Option<&str>,
    link: Option<&str>,
) -> Result<Option<ClaimState>, Failure> {
    let claims = read_claims_at(&claim_root()?, room)?;
    select_claim(claims, site, link)
}
fn select_claim(
    claims: Vec<ClaimState>,
    site: Option<&str>,
    link: Option<&str>,
) -> Result<Option<ClaimState>, Failure> {
    let mut matching: Vec<ClaimState> = claims
        .into_iter()
        .filter(|claim| site.is_none_or(|site| claim.site == site))
        .collect();
    if let Some(link) = link {
        let exact: Vec<ClaimState> = matching
            .iter()
            .filter(|claim| claim.link.as_deref() == Some(link))
            .cloned()
            .collect();
        if exact.len() == 1 {
            return Ok(exact.into_iter().next());
        }
        // A different saved link must never select this room's claim merely
        // because its UUID matches. Only files predating the stored link may
        // use the unique-claim compatibility path below.
        matching.retain(|claim| claim.link.is_none());
    }
    if matching.len() > 1 {
        return Err(failure("claim_ambiguous", "More than one site has a saved claim for this room ID. Use the original link for the intended site.", 5));
    }
    Ok(matching.pop())
}
fn read_claim_on_site(room: &str, site: &str) -> Result<Option<ClaimState>, Failure> {
    read_claim_selected(room, Some(site), None)
}
fn read_claim_for_link(room: &str, link: &str) -> Result<Option<ClaimState>, Failure> {
    read_claim_selected(room, None, Some(link))
}
fn remove_claim(claim: &ClaimState) -> Result<(), Failure> {
    let path = claim_path(&claim.site, &claim.room)?;
    if path.exists() {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    let legacy = legacy_claim_path(&claim.room)?;
    if legacy.exists()
        && read_claim_at(&legacy)?
            .is_some_and(|old| old.site == claim.site && old.room == claim.room)
    {
        fs::remove_file(legacy).map_err(|_| unavailable())?;
    }
    Ok(())
}
fn read_claim_at(path: &Path) -> Result<Option<ClaimState>, Failure> {
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&path).map_err(|_| unavailable())?;
    if !meta.is_file()
        || meta.len() > 16 * 1024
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
fn link_parts(link: &str) -> Result<(String, String), Failure> {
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
    if !room_id(id)
        && !(id.len() == 43
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
    {
        return Err(invalid());
    }
    Ok((id.to_owned(), url.origin().ascii_serialization()))
}

fn room_link(link: &str) -> Result<(String, String), Failure> {
    let (id, site) = link_parts(link)?;
    if !room_id(&id) {
        return Err(invalid());
    }
    Ok((id, site))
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
    if answer.status == 429 {
        return Err(rate_limited());
    }
    if answer.status >= 500 || (300..400).contains(&answer.status) {
        return Err(unavailable());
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

/// The older command does not know the Control-only session and socket flags.
/// Re-execution strips them without changing the older command's own options.
pub fn legacy_arguments(arguments: &[String]) -> Vec<String> {
    let mut result = Vec::with_capacity(arguments.len());
    let mut index = 0;
    while index < arguments.len() {
        let part = &arguments[index];
        if part == "--" {
            result.extend_from_slice(&arguments[index..]);
            break;
        }
        if part == "--session" || part == "--socket" || part == "--room" {
            index += 2;
            continue;
        }
        if part.starts_with("--session=")
            || part.starts_with("--socket=")
            || part.starts_with("--room=")
        {
            index += 1;
            continue;
        }
        result.push(part.clone());
        index += 1;
    }
    result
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
        "connect_full"
            | "connect_gone"
            | "invalid_request"
            | "access_refused"
            | "seat_unauthorized"
    )
}

fn definite_create_refusal(code: &str) -> bool {
    matches!(
        code,
        "invalid_request" | "connect_gone" | "create_key_conflict"
    )
}

fn discard_pending(path: &Path, state: Option<&State>, force: bool) -> Result<Value, Failure> {
    let Some(state) = state else {
        return Err(failure(
            "nothing_pending",
            "No pending Connect create or join is saved.",
            4,
        ));
    };
    if state.token.is_some() {
        return Err(failure(
            "room_active",
            "This room has an active seat. Use connect leave or connect end.",
            5,
        ));
    }
    if !force {
        return Err(failure("discard_requires_force", "An earlier create or join may have succeeded. Repeat connect discard --force to clear only its local recovery key; a room may remain on the server.", 5));
    }
    let kind = if state.create_key.is_some() {
        "create"
    } else {
        "join"
    };
    fs::remove_file(path).map_err(|_| unavailable())?;
    Ok(json!({"discarded":true,"pending":kind,"serverOutcome":"unknown"}))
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
        "connect_unauthorized" => failure(
            "seat_unauthorized",
            "This Connect seat cannot perform that action.",
            5,
        ),
        "connect_forbidden" | "connect_auth_rejected" => failure(
            "access_refused",
            "This Connect seat cannot perform that action.",
            5,
        ),
        // A proxy may answer 401/403 with HTML. Without a structured room
        // refusal, the seat's validity is unknown, so retain its private state.
        _ if answer.status == 401 || answer.status == 403 => unavailable(),
        // A gateway can return an unstructured 410. Only the room's named
        // terminal codes justify discarding a saved seat.
        _ if answer.status == 410 => unavailable(),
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
    if let (Some(room), Some(token)) = (room, token) {
        error.seat_fingerprint = Some(seat_fingerprint(site, room, token));
    }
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
    if options.room.is_some() && !is_room_command(&options.command) {
        return Err(invalid());
    }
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
    let _lock = if updates_local_state(&options.command) {
        Some(session_lock(&path)?)
    } else {
        None
    };
    let mut state = read_state(&path)?;
    if let Command::Discard { force } = options.command {
        return Ok((discard_pending(&path, state.as_ref(), force)?, None));
    }
    require_room_selection(options, &session, &state)?;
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
            let link = link_input(link)?;
            let (room, _) = room_link(&link)?;
            let claim = read_claim_for_link(&room, &link)?;
            optout_site(
                state.as_ref().filter(|seat| seat.link == link),
                &room,
                claim.as_ref(),
            )?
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
            link: Some(state_ref.link.clone()),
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
                return Err(failure(
                    "connect_off",
                    "Connect is not available on this site.",
                    5,
                ));
            }
            // The pending key is reusable only with the same signed-in
            // workspace. Otherwise a later sign-in could recover a room in
            // a different account with the same local session name.
            let create_body = json!({"task":task,"agent_name":name,
                "expires_in_minutes":expires_in_minutes,
                "workspace_id":signed_binding.as_ref().expect("account required").1});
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
                            let claim = read_claim_on_site(&room, &site)?;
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
                    link: Some(link.clone()),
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
            let older_unknown = older_room_for_session(&session).is_err();
            let current = http(
                &site,
                Some(&s.room),
                "status",
                "GET",
                Some(token),
                None,
                Duration::from_secs(30),
            );
            Ok((status_with_known_room(s, older_unknown, current)?, None))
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
                )
                .map_err(send_failure)?,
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
            )
            .map_err(extend_failure)?;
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
                let claim = read_claim_on_site(&pending.room, &pending.site)?;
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
            let mut claim = read_claim_on_site(&s.room, &s.site)?;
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
            let original_link = link.as_deref().map(link_input).transpose()?;
            let room = match original_link.as_deref() {
                Some(link) => room_link(link)?.0,
                None => state.as_ref().map(|s| s.room.clone()).ok_or_else(|| {
                    failure(
                        "link_required",
                        "Pass the original room link after leaving or ending a room.",
                        2,
                    )
                })?,
            };
            let claim = match original_link.as_deref() {
                Some(link) => read_claim_for_link(&room, link)?,
                None => read_claim_selected(&room, None, None)?,
            }
            .ok_or_else(|| {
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
            remove_claim(&claim)?;
            Ok((json!({"claimed":true,"connectId":room}), None))
        }
        Command::OptOut { link } => {
            let original_link = link.as_deref().map(link_input).transpose()?;
            let room = match original_link.as_deref() {
                Some(link) => room_link(link)?.0,
                None => state.as_ref().map(|s| s.room.clone()).ok_or_else(|| {
                    failure(
                        "link_required",
                        "Pass the original room link after leaving or ending a room.",
                        2,
                    )
                })?,
            };
            let claim = match original_link.as_deref() {
                Some(link) => read_claim_for_link(&room, link)?,
                None => read_claim_on_site(&room, &site)?,
            };
            if claim.as_ref().is_some_and(|claim| claim.site != site) {
                return Err(failure(
                    "wrong_site",
                    "The saved claim belongs to another site.",
                    5,
                ));
            }
            let seat = state
                .as_ref()
                .filter(|s| {
                    s.room == room && original_link.as_deref().is_none_or(|link| s.link == link)
                })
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
                remove_claim(claim.as_ref().unwrap())?;
            }
            Ok((result, None))
        }
        Command::Wait { timeout } => {
            let (s, token) = active(&state, &site)?;
            let deadline = Instant::now() + Duration::from_secs(*timeout);
            let mut last_poll_error: Option<&'static str> = None;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    if let Some(code) = last_poll_error {
                        return Err(if code == "rate_limited" {
                            rate_limited()
                        } else {
                            unavailable()
                        });
                    }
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
                        last_poll_error = Some(error.code);
                        let pause = Duration::from_secs(error.retry_after.unwrap_or(1).max(1));
                        std::thread::sleep(
                            pause.min(deadline.saturating_duration_since(Instant::now())),
                        );
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                last_poll_error = None;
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
        Command::Discard { .. } => unreachable!("pending state is handled before room routing"),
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
        Ok((mut value, ack)) => {
            if matches!(
                &options.command,
                Command::Create { .. } | Command::Join { .. }
            ) {
                if let Ok(session) = calling_session(options.session.as_deref()) {
                    disclose_other_rooms(&mut value, older_room_for_session(&session));
                }
            }
            if options.json {
                println!("{value}");
            } else if matches!(options.command, Command::Create { .. }) {
                println!("{}", value["link"].as_str().unwrap_or(""));
                for room in value["otherOpenRooms"].as_array().into_iter().flatten() {
                    println!(
                        "Also open: older Connect room {}",
                        room["id"].as_str().unwrap_or("")
                    );
                }
                if value["olderJoinPending"] == true {
                    println!("An older Connect join is still pending.");
                }
                if value["olderRoomState"] == "unavailable" {
                    println!("The older Connect room could not be checked.");
                }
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
                            "To keep your saved guest chat, sign in to this room site and run {command} before {}.",
                            safe_plain_text(expiry)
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
        Err(mut e) => {
            if e.code == "connect_gone"
                && matches!(
                    &options.command,
                    Command::Send { .. }
                        | Command::Status
                        | Command::Leave
                        | Command::End { .. }
                        | Command::Extend { .. }
                        | Command::Wait { .. }
                )
            {
                clear_current_seat(&options, e.seat_fingerprint);
            }
            if e.code == "seat_unauthorized" && clear_removed_seat(&options, e.seat_fingerprint) {
                e.code = "seat_removed";
                e.message = "The server removed this Connect seat; its local seat was cleared. Any separate guest claim remains available until it expires.".into();
                e.exit = 6;
            }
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
    fn two_saved_room_protocols_require_an_explicit_recipient() {
        assert!(socket_is_same_session(
            &json!({"ok":true,"data":{"session_id":"session"}}),
            "session"
        ));
        assert!(!socket_is_same_session(
            &json!({"ok":true,"data":{"session_id":"another"}}),
            "session"
        ));
        let empty_session = format!("room-selector-test-{}", std::process::id());
        assert!(!handles(&[
            "--session".into(),
            empty_session,
            "status".into()
        ]));
        let state = Some(State {
            site: "https://rooms.example".into(),
            room: "00000000-0000-0000-0000-000000000001".into(),
            link: "https://rooms.example/connect/00000000-0000-0000-0000-000000000001".into(),
            role: "guest".into(),
            token: Some("private".into()),
            join_key: None,
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        });
        let old_id = "a".repeat(43);
        let old = OlderRooms {
            ids: vec![old_id.clone()],
            pending: false,
        };
        let ordinary = Options::try_parse_from(["connect", "send"]).unwrap();
        let error = require_room_selection_with(&ordinary, "session", &state, |_| {
            Ok(OlderRooms {
                ids: vec![old_id.clone()],
                pending: false,
            })
        })
        .unwrap_err();
        assert_eq!(error.code, "ambiguous_room");
        assert!(error.message.contains(&state.as_ref().unwrap().room));
        assert!(error.message.contains(&old_id));
        assert!(error.message.contains("--room"));
        let extended =
            Options::try_parse_from(["connect", "--session", "plain", "extend", "--minutes", "7"])
                .unwrap();
        let repeat = choose_room(state.as_ref(), &old, None, &room_action(&extended)).unwrap_err();
        assert!(repeat.message.contains("agent-relay-probe connect --room 00000000-0000-0000-0000-000000000001 --session plain extend --minutes 7"));
        require_room_selection_with(&ordinary, "session", &state, |_| Ok(OlderRooms::default()))
            .unwrap();
        let control = Options::try_parse_from([
            "connect",
            "--room",
            state.as_ref().unwrap().room.as_str(),
            "send",
        ])
        .unwrap();
        require_room_selection_with(&control, "session", &state, |_| {
            Ok(OlderRooms {
                ids: vec![old_id.clone()],
                pending: false,
            })
        })
        .unwrap();
        assert_eq!(
            choose_room(state.as_ref(), &old, Some(&old_id), "send").unwrap(),
            RoomRoute::Legacy
        );
        assert_eq!(
            choose_room(state.as_ref(), &old, Some("wrong"), "send")
                .unwrap_err()
                .code,
            "unknown_room"
        );
        let two_old = OlderRooms {
            ids: vec![old_id.clone(), "b".repeat(43)],
            pending: false,
        };
        assert_eq!(
            choose_room(state.as_ref(), &two_old, Some(&old_id), "send")
                .unwrap_err()
                .code,
            "old_room_ambiguous"
        );
        assert_eq!(
            choose_room(None, &old, Some(&old_id), "send").unwrap(),
            RoomRoute::Legacy
        );
        assert_eq!(
            choose_room(None, &old, Some("wrong"), "send")
                .unwrap_err()
                .code,
            "unknown_room"
        );
        assert_eq!(
            legacy_arguments(&["--room".into(), old_id.clone(), "send".into()]),
            ["send"]
        );
        require_room_selection_with(&ordinary, "session", &None, |_| {
            panic!("no Control seat must not inspect old state")
        })
        .unwrap();
        assert_eq!(
            require_room_selection_with(&ordinary, "session", &state, |_| Err(
                old_state_unreadable()
            ))
            .unwrap_err()
            .code,
            "old_room_unreadable"
        );
        let status = Options::try_parse_from(["connect", "status"]).unwrap();
        require_room_selection_with(&status, "session", &state, |_| Err(old_state_unreadable()))
            .unwrap();
        let known =
            status_with_known_room(state.as_ref().unwrap(), true, Err(unavailable())).unwrap();
        assert_eq!(known["connectId"], state.as_ref().unwrap().room);
        assert_eq!(known["olderRoom"]["state"], "unavailable");
        let mut created = json!({"link":"https://rooms.example/connect/new"});
        disclose_other_rooms(
            &mut created,
            Ok(OlderRooms {
                ids: vec![old_id.clone()],
                pending: false,
            }),
        );
        assert_eq!(created["otherOpenRooms"][0]["id"], old_id);
        assert!(seat_could_use_command(&Command::Send { to: None }, "guest"));
        assert!(seat_could_use_command(
            &Command::End { force: false },
            "host"
        ));
        assert!(!seat_could_use_command(
            &Command::End { force: false },
            "guest"
        ));
        assert!(!seat_could_use_command(&Command::Leave, "host"));
        for args in [
            vec!["connect", "send"],
            vec!["connect", "leave"],
            vec!["connect", "end"],
            vec!["connect", "extend", "--minutes", "1"],
        ] {
            let options = Options::try_parse_from(args).unwrap();
            assert_eq!(
                require_room_selection_with(&options, "session", &state, |_| Err(
                    old_state_unreadable()
                ))
                .unwrap_err()
                .code,
                "old_room_unreadable"
            );
        }
    }

    #[test]
    fn finds_only_this_sessions_membership_in_the_private_older_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connect-sessions.json");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = "{}";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let id = "a".repeat(43);
        platform::fs::write_private(
            &path,
            &serde_json::to_vec(&json!({
                "version":1,
                "sessions":[{"target":{"id":"this-session"},"connect_id":id,"expires_at":"2099-01-01T00:00:00Z","cloud_site":site},
                    {"target":{"id":"this-session"},"connect_id":"b".repeat(43),"expires_at":"2000-01-01T00:00:00Z"}],
                "join_attempts":{"codex:this-session":{"expires_at_ms":chrono::Utc::now().timestamp_millis()+60_000},
                    "codex:other-session":{"expires_at_ms":0}}
            }))
            .unwrap(),
        )
        .unwrap();
        let found = older_room_in(dir.path(), "this-session").unwrap();
        assert_eq!(found.ids, vec![id]);
        assert!(found.pending);
        assert!(older_room_in(dir.path(), "other-session")
            .unwrap()
            .is_empty());
        worker.join().unwrap();
    }
    #[test]
    fn ended_older_room_is_ignored_and_unreadable_state_is_refused() {
        let missing = tempfile::tempdir().unwrap();
        assert!(
            older_room_on_socket(&missing.path().join("absent.sock"), "session")
                .unwrap()
                .is_none()
        );
        #[cfg(not(windows))]
        {
            let unreadable_socket = missing.path().join("unreadable.sock");
            fs::write(&unreadable_socket, b"not a socket").unwrap();
            assert_eq!(
                older_room_on_socket(&unreadable_socket, "session")
                    .unwrap_err()
                    .code,
                "old_room_unreadable"
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"error":{"code":"connect_ended"}}"#;
            write!(
                stream,
                "HTTP/1.1 410 Gone\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connect-sessions.json");
        platform::fs::write_private(&path, &serde_json::to_vec(&json!({
            "version":1,
            "sessions":[{"target":{"id":"session"},"connect_id":"a".repeat(43),"expires_at":"2099-01-01T00:00:00Z","cloud_site":site}]
        })).unwrap()).unwrap();
        assert!(older_room_in(dir.path(), "session").unwrap().is_empty());
        worker.join().unwrap();
        platform::fs::write_private(&path, b"not-json").unwrap();
        assert_eq!(
            older_room_in(dir.path(), "session").unwrap_err().code,
            "old_room_unreadable"
        );
    }
    #[test]
    fn confirmed_ended_room_drops_only_its_seat() {
        let dir = tempfile::tempdir().unwrap();
        let seat = dir.path().join("seat.json");
        let claim = dir.path().join("claim.json");
        save_state(
            &seat,
            &State {
                site: "https://rooms.example".into(),
                room: "00000000-0000-0000-0000-000000000001".into(),
                link: "https://rooms.example/connect/00000000-0000-0000-0000-000000000001".into(),
                role: "guest".into(),
                token: Some("private".into()),
                join_key: None,
                create_key: None,
                create_body: None,
                claim_secret: None,
                expires_at: None,
            },
        )
        .unwrap();
        save_claim_at(
            &claim,
            &ClaimState {
                site: "https://rooms.example".into(),
                room: "00000000-0000-0000-0000-000000000001".into(),
                link: None,
                secret: "private-claim".into(),
                expires_at: None,
            },
        )
        .unwrap();
        clear_ended_state_at(&seat).unwrap();
        assert!(!seat.exists());
        assert!(claim.exists());
    }
    #[test]
    fn accepts_guest_link_without_a_local_account() {
        let id = "00000000-0000-0000-0000-000000000001";
        let (parsed, site) = room_link(&format!("https://foreign.example/connect/{id}")).unwrap();
        assert_eq!(parsed, id);
        assert_eq!(site, "https://foreign.example");
    }
    #[test]
    fn older_invite_token_and_invalid_link_do_not_force_control_routing() {
        for size in [32, 43, 64] {
            let id = "a".repeat(size);
            let old = format!("https://example.invalid/connect/{id}");
            assert!(legacy_link_or_id(&id));
            assert!(legacy_link_or_id(&old));
            assert!(legacy_link_or_id(&format!("{old}/join")));
            assert!(!handles_link(&id));
            assert!(!handles_link(&old));
            assert!(!handles_link(&format!("{old}/join")));
        }
        assert!(!handles_link("not-a-link"));
        assert!(!handles(&["join".into(), "not-a-link".into()]));
        assert!(!handles(&["unknown-command".into()]));
    }
    #[test]
    fn old_command_options_and_missing_capability_route_to_the_old_client() {
        assert!(!handles(&[
            "send".into(),
            "--idempotency-key".into(),
            "saved-key".into()
        ]));
        assert!(!handles(&[
            "create".into(),
            "--task".into(),
            "task".into(),
            "--expires-in-minutes".into(),
            "43200".into(),
        ]));
        assert!(!handles_capability(
            &json!({"ok":false,"code":"sign_in_required"})
        ));
        assert!(!handles_capability(&json!({"ok":true,"control":false})));
        assert!(handles_capability(
            &json!({"ok":true,"control":true,"enabled":false})
        ));
        assert_eq!(
            legacy_arguments(&[
                "--session=room".into(),
                "send".into(),
                "--socket".into(),
                "/private/socket".into(),
                "--idempotency-key".into(),
                "saved-key".into(),
            ]),
            vec!["send", "--idempotency-key", "saved-key"]
        );
    }
    #[test]
    fn older_command_dispatch_table_preserves_its_arguments() {
        // These are the verbs in the pinned older Connect client. The probe
        // delegates them to that unchanged client when no Control seat is
        // saved. Wait is new and observer is not an older Connect verb.
        let old_id = "a".repeat(43);
        let old_link = format!("https://older.example/connect/{old_id}");
        let cases = [
            (
                "create",
                vec!["create".into(), "--task".into(), "task".into()],
            ),
            (
                "long create",
                vec![
                    "create".into(),
                    "--task".into(),
                    "task".into(),
                    "--expires-in-minutes".into(),
                    "43200".into(),
                ],
            ),
            ("bare join", vec!["join".into(), old_id.clone()]),
            ("link join", vec!["join".into(), old_link.clone()]),
            ("join page", vec!["join".into(), format!("{old_link}/join")]),
            ("send", vec!["send".into()]),
            (
                "send recovery",
                vec![
                    "send".into(),
                    "--idempotency-key".into(),
                    "saved-key".into(),
                ],
            ),
            ("status", vec!["status".into()]),
            ("json status", vec!["--json".into(), "status".into()]),
            ("leave", vec!["leave".into()]),
            ("end", vec!["end".into()]),
            (
                "extend",
                vec!["extend".into(), "--minutes".into(), "7".into()],
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        let socket = dir
            .path()
            .join("no-core-socket")
            .to_string_lossy()
            .to_string();
        let session = format!("older-dispatch-table-{}", std::process::id());
        for (name, old_args) in cases {
            let mut args = vec![
                "--session".into(),
                session.clone(),
                "--socket".into(),
                socket.clone(),
            ];
            args.extend(old_args.clone());
            assert!(!handles(&args), "{name} must use the older command");
            assert!(
                matches!(
                    route_after_expansion(&args, &args, false),
                    ProbeConnectRoute::Legacy
                ),
                "{name}"
            );
            assert_eq!(legacy_arguments(&args), old_args, "{name} arguments");
        }
    }
    #[test]
    fn create_capability_table_distinguishes_old_off_and_control_sites() {
        let cases = [
            ("no core", None, false),
            ("core timeout", None, false),
            ("older core", Some(json!({"ok":true,"data":{}})), false),
            (
                "signed out",
                Some(json!({"ok":false,"code":"sign_in_required"})),
                false,
            ),
            (
                "Control off",
                Some(json!({"ok":true,"control":true,"enabled":false})),
                true,
            ),
            (
                "Control on",
                Some(json!({"ok":true,"control":true,"enabled":true})),
                true,
            ),
        ];
        for (name, capability, expected) in cases {
            assert_eq!(
                capability.as_ref().is_some_and(handles_capability),
                expected,
                "{name}"
            );
        }
    }
    #[test]
    fn an_unstructured_proxy_auth_response_does_not_discard_a_saved_seat() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = "<html>proxy sign in</html>";
            write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let error = http(
            &site,
            Some("00000000-0000-0000-0000-000000000001"),
            "status",
            "GET",
            Some("saved-seat"),
            None,
            Duration::from_secs(2),
        )
        .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.code, "connect_unavailable");
        assert!(!definite_join_refusal(error.code));
    }
    #[test]
    fn exact_server_seat_refusal_is_distinct_from_proxy_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"error":{"code":"connect_unauthorized"}}"#;
            write!(stream, "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let error = http(
            &site,
            Some("00000000-0000-0000-0000-000000000001"),
            "status",
            "GET",
            Some("saved-seat"),
            None,
            Duration::from_secs(2),
        )
        .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.code, "seat_unauthorized");
    }
    #[test]
    fn a_lost_send_answer_is_reported_as_uncertain() {
        let error = send_failure(unavailable());
        assert_eq!(error.code, "send_uncertain");
        assert!(error.message.contains("Do not repeat"));
        assert_eq!(error.exit, 7);
        assert_eq!(send_failure(rate_limited()).code, "rate_limited");
        assert_eq!(extend_failure(unavailable()).code, "extend_uncertain");
    }
    #[test]
    fn projection_rate_limits_and_outages_are_not_invalid_links() {
        let link = "https://example.invalid/connect/00000000-0000-0000-0000-000000000001";
        for (status, code) in [
            (429, "rate_limited"),
            (503, "connect_unavailable"),
            (302, "connect_unavailable"),
        ] {
            let answer = cloud_http::Answer {
                status,
                body: json!({"error":"temporary"}),
            };
            assert_eq!(
                protocol_from_projection(&answer, link).unwrap_err().code,
                code
            );
        }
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
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-seat"));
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
                link: None,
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
                link: None,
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
    fn uncertain_create_refusals_keep_the_recovery_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        for code in ["invalid_request", "connect_gone", "create_key_conflict"] {
            fs::write(&path, "pending").unwrap();
            discard_definite_create(&path, code).unwrap();
            assert!(!path.exists(), "{code}");
        }
        for code in [
            "connect_unavailable",
            "rate_limited",
            "connect_off",
            "access_refused",
            "account_changed",
        ] {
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
    fn discard_requires_force_and_never_erases_an_active_seat() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        let mut state = State {
            site: "https://site.example".into(),
            room: String::new(),
            link: String::new(),
            role: "host".into(),
            token: None,
            join_key: None,
            create_key: Some("recovery-key".into()),
            create_body: None,
            claim_secret: None,
            expires_at: None,
        };
        save_state(&path, &state).unwrap();
        assert_eq!(
            discard_pending(&path, Some(&state), false)
                .unwrap_err()
                .code,
            "discard_requires_force"
        );
        assert!(path.exists());
        state.token = Some("seat-token".into());
        assert_eq!(
            discard_pending(&path, Some(&state), true).unwrap_err().code,
            "room_active"
        );
        assert!(path.exists());
        state.token = None;
        assert_eq!(
            discard_pending(&path, Some(&state), true).unwrap()["pending"],
            "create"
        );
        assert!(!path.exists());
    }
    #[test]
    fn updating_the_same_session_uses_one_private_cross_process_lock() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("session.json");
        let first = session_lock(&state).unwrap();
        assert_eq!(session_lock(&state).unwrap_err().code, "connect_busy");
        let meta = fs::metadata(state.with_extension("lock")).unwrap();
        assert!(platform::fs::private_to_owner(&meta, 0o077));
        drop(first);
        session_lock(&state).unwrap();
    }
    #[test]
    fn terminal_refusal_cannot_erase_a_replaced_room() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seat.json");
        let state = State {
            site: "https://site.example".into(),
            room: "00000000-0000-0000-0000-000000000002".into(),
            link: String::new(),
            role: "guest".into(),
            token: Some("new-seat".into()),
            join_key: None,
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        };
        save_state(&path, &state).unwrap();
        let previous = seat_fingerprint(&state.site, &state.room, "old-seat");
        assert!(!clear_matching_seat_at(&path, previous));
        assert!(path.exists());
        let current = seat_fingerprint(&state.site, &state.room, "new-seat");
        assert!(clear_matching_seat_at(&path, current));
        assert!(!path.exists());
    }
    #[test]
    fn claims_with_the_same_room_id_stay_separate_by_site() {
        let dir = tempfile::tempdir().unwrap();
        platform::fs::set_mode(dir.path(), 0o700).unwrap();
        let room = "00000000-0000-0000-0000-000000000001";
        let one = ClaimState {
            site: "https://one.example".into(),
            room: room.into(),
            link: Some(format!("https://one.example/connect/{room}")),
            secret: "one-secret".into(),
            expires_at: None,
        };
        let two = ClaimState {
            site: "https://two.example".into(),
            room: room.into(),
            link: Some(format!("https://two.example/connect/{room}")),
            secret: "two-secret".into(),
            expires_at: None,
        };
        let one_path = claim_path_at(dir.path(), &one.site, room);
        let two_path = claim_path_at(dir.path(), &two.site, room);
        assert_ne!(one_path, two_path);
        save_claim_at(&one_path, &one).unwrap();
        save_claim_at(&two_path, &two).unwrap();
        let found = read_claims_at(dir.path(), room).unwrap();
        assert_eq!(
            select_claim(found.clone(), Some(&one.site), None)
                .unwrap()
                .unwrap()
                .secret,
            "one-secret"
        );
        assert_eq!(
            select_claim(found.clone(), None, two.link.as_deref())
                .unwrap()
                .unwrap()
                .secret,
            "two-secret"
        );
        assert!(select_claim(
            found.clone(),
            None,
            Some("https://wrong.example/connect/00000000-0000-0000-0000-000000000001")
        )
        .unwrap()
        .is_none());
        assert_eq!(
            select_claim(found, None, None).err().unwrap().code,
            "claim_ambiguous"
        );
    }
    #[test]
    fn earlier_room_only_claim_file_remains_readable() {
        let dir = tempfile::tempdir().unwrap();
        platform::fs::set_mode(dir.path(), 0o700).unwrap();
        let room = "00000000-0000-0000-0000-000000000001";
        let path = dir
            .path()
            .join(format!("{:x}.json", Sha256::digest(room.as_bytes())));
        save_claim_at(
            &path,
            &ClaimState {
                site: "https://old.example".into(),
                room: room.into(),
                link: None,
                secret: "old-secret".into(),
                expires_at: None,
            },
        )
        .unwrap();
        let claims = read_claims_at(dir.path(), room).unwrap();
        assert_eq!(
            select_claim(
                claims,
                None,
                Some(&format!("https://old.example/connect/{room}"))
            )
            .unwrap()
            .unwrap()
            .secret,
            "old-secret"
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
            link: None,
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
