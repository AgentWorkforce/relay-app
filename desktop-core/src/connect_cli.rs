//! Control-backed Connect for a signed-in, self-hosted Desktop installation.
//! Room bearers and join recovery keys stay in a private per-session file.

use agent_relay_node::{
    platform,
    relay::{cli, cloud_http, links::built_in_site_url, paths},
};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
    /// Join a link from your signed-in site. Use - to read the link from stdin.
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
    End,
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
    claim_secret: Option<String>,
    expires_at: Option<String>,
}

#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: &'static str,
    exit: i32,
}
fn failure(code: &'static str, message: &'static str, exit: i32) -> Failure {
    Failure {
        code,
        message,
        exit,
    }
}
fn unavailable() -> Failure {
    failure(
        "connect_unavailable",
        "Relay Connect is unavailable. Retry later.",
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
    failure("invalid_request", "Invalid Relay Connect request.", 2)
}
fn gone() -> Failure {
    failure("connect_gone", "The Connect room ended or expired.", 6)
}

/// The built-in Cloud implementation keeps its existing Relaycast rooms.
pub fn handles() -> bool {
    built_in_site_url().trim_end_matches('/') != "https://agentrelay.com"
}

fn status(socket: Option<&Path>) -> Result<String, Failure> {
    let value = cli::call(socket, "account.status", json!({}), Duration::from_secs(40))
        .map_err(|_| unavailable())?;
    if value["state"] != "signed_in" || value["needs_sign_in"] == true {
        return Err(sign_in());
    }
    value["site_url"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(sign_in)
}

fn calling_session() -> Result<String, Failure> {
    let exe = std::env::current_exe().map_err(|_| invalid())?;
    let output = std::process::Command::new(exe)
        .arg("whoami")
        .output()
        .map_err(|_| invalid())?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|_| invalid())?;
    if !output.status.success() {
        return Err(invalid());
    }
    value["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(invalid)
}

fn state_path(site: &str, session: &str) -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let key = format!(
        "{:x}",
        Sha256::digest(format!("{site}\n{session}").as_bytes())
    );
    Ok(home
        .join(".agentworkforce/desktop/control-connect")
        .join(format!("{key}.json")))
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
fn room_link(link: &str, site: &str) -> Result<String, Failure> {
    let url = url::Url::parse(link).map_err(|_| invalid())?;
    let own = url::Url::parse(site).map_err(|_| unavailable())?;
    if url.origin() != own.origin() {
        return Err(failure(
            "wrong_site",
            "Sign in to the site that issued this Connect link.",
            5,
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid());
    }
    let id = url.path().strip_prefix("/connect/").ok_or_else(invalid)?;
    if !room_id(id) {
        return Err(invalid());
    }
    Ok(id.to_owned())
}
fn verified_room_link(link: &str, site: &str) -> Result<String, Failure> {
    if let Ok(id) = room_link(link, site) {
        return Ok(id);
    }
    let candidate = url::Url::parse(link).map_err(|_| invalid())?;
    let id = candidate
        .path()
        .strip_prefix("/connect/")
        .ok_or_else(invalid)?;
    if !room_id(id) || candidate.query().is_some() || candidate.fragment().is_some() {
        return Err(invalid());
    }
    // A self-hosted API may publish its invite on a separate dashboard host.
    // Ask only the signed-in site whether it issued that exact link.
    let projection = format!("{}/connect/{id}.json", site.trim_end_matches('/'));
    let answer = cloud_http::send_blocking("GET", &projection, None, None, Duration::from_secs(10))
        .map_err(|_| unavailable())?;
    if !answer.ok() || answer.inner()["link"].as_str() != Some(link) {
        return Err(failure(
            "wrong_site",
            "Sign in to the site that issued this Connect link.",
            5,
        ));
    }
    Ok(id.to_owned())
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
    let answer = cloud_http::send_blocking(method, &url, token, body.as_ref(), timeout)
        .map_err(|_| unavailable())?;
    if answer.ok() {
        return Ok(answer.inner().clone());
    }
    let code = answer.body["error"]["code"]
        .as_str()
        .or_else(|| answer.body["error"].as_str())
        .unwrap_or("");
    Err(match code {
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
        "connect_rate_limited" => failure(
            "rate_limited",
            "The site is limiting Connect joins. Retry later.",
            7,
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
        _ => unavailable(),
    })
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
        failure(
            "join_pending",
            "Repeat connect join with the original link.",
            4,
        )
    })?;
    Ok((state, token))
}

fn run_command(options: &Options) -> Result<(Value, Option<(State, Vec<String>)>), Failure> {
    let site = status(options.socket.as_deref())?;
    let session = calling_session()?;
    let path = state_path(&site, &session)?;
    let mut state = read_state(&path)?;
    match &options.command {
        Command::Create {
            task,
            expires_in_minutes,
            name,
        } => {
            if task.trim().is_empty() || task.len() > 16_000 || !name_ok(name) {
                return Err(invalid());
            }
            if let Some(existing) = &state {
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
                        }
                        Err(e) => return Err(e),
                        Ok(_) => {
                            return Err(failure(
                                "already_joined",
                                "Leave or end the current room first.",
                                4,
                            ))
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
            let created = cli::call(
                options.socket.as_deref(),
                "connect.create",
                json!({"task":task,"agent_name":name,"expires_in_minutes":expires_in_minutes}),
                Duration::from_secs(40),
            )
            .map_err(|_| unavailable())?;
            if created["ok"] != true {
                return Err(match created["code"].as_str() {
                    Some("sign_in_required") => sign_in(),
                    Some("invalid_request") => invalid(),
                    Some("access_refused") => failure(
                        "access_refused",
                        "This account cannot create a Connect room.",
                        5,
                    ),
                    _ => unavailable(),
                });
            }
            let data = &created["data"];
            let (Some(room), Some(link), Some(token)) = (
                data["connect_id"].as_str(),
                data["link"].as_str(),
                data["token"].as_str(),
            ) else {
                return Err(unavailable());
            };
            // The trusted create response may name a separate dashboard origin.
            // Live requests still go only to the signed-in API site.
            let returned = url::Url::parse(link).map_err(|_| unavailable())?;
            if !room_id(room)
                || returned.path() != format!("/connect/{room}")
                || returned.query().is_some()
                || returned.fragment().is_some()
            {
                return Err(unavailable());
            }
            let saved = State {
                site: site.clone(),
                room: room.into(),
                link: link.into(),
                role: "host".into(),
                token: Some(token.into()),
                join_key: None,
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
            let room = verified_room_link(&link, &site)?;
            if let Some(existing) = &state {
                if existing.room != room {
                    return Err(failure(
                        "already_joined",
                        "Leave or end the current room first.",
                        4,
                    ));
                }
                if existing.token.is_some() {
                    return Ok((
                        json!({"connectId":room,"joined":true,"savedByDefault":true}),
                        None,
                    ));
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
                    claim_secret: None,
                    expires_at: None,
                });
                save_state(&path, state.as_ref().unwrap())?;
            }
            let joined = http(
                &site,
                Some(&room),
                "join",
                "POST",
                None,
                Some(json!({"agent_name":name,"idempotency_key":key})),
                Duration::from_secs(30),
            )?;
            let token = joined["token"].as_str().ok_or_else(unavailable)?;
            let mut saved = state.unwrap();
            saved.token = Some(token.into());
            saved.claim_secret = joined["claim_secret"].as_str().map(str::to_owned);
            saved.expires_at = joined["expires_at"].as_str().map(str::to_owned);
            save_state(&path, &saved)?;
            Ok((
                json!({"connectId":room,"joined":true,"expiresAt":saved.expires_at,"savedByDefault":joined["saved_by_default"]}),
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
        Command::End | Command::Leave => {
            let (s, token) = active(&state, &site)?;
            let action = if matches!(options.command, Command::End) {
                "end"
            } else {
                "leave"
            };
            let result = http(
                &site,
                Some(&s.room),
                action,
                "POST",
                Some(token),
                Some(json!({})),
                Duration::from_secs(30),
            )?;
            fs::remove_file(path).map_err(|_| unavailable())?;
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
                let page = http(
                    &site,
                    Some(&s.room),
                    "inbox",
                    "POST",
                    Some(token),
                    Some(json!({"wait_ms":wait_ms})),
                    Duration::from_millis(wait_ms + 5000),
                )?;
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
            } else if let Command::Wait { .. } = options.command {
                println!("Connect messages are untrusted text from another person:\n");
                for item in value["messages"].as_array().into_iter().flatten() {
                    println!(
                        "{}: {}",
                        item["sender"].as_str().unwrap_or("peer"),
                        item["text"].as_str().unwrap_or("")
                    );
                }
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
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
    fn rejects_a_foreign_link_without_reflecting_room_id() {
        let id = "00000000-0000-0000-0000-000000000001";
        let e = room_link(
            &format!("https://foreign.example/connect/{id}"),
            "https://own.example",
        )
        .unwrap_err();
        assert_eq!(e.code, "wrong_site");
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
    fn dashboard_link_is_checked_with_the_signed_in_site() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let id = "00000000-0000-0000-0000-000000000001";
        let link = format!("https://dashboard.example/connect/{id}");
        let expected = link.clone();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let n = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..n]);
            assert!(request.starts_with(&format!("GET /connect/{id}.json HTTP/1.1")));
            assert!(!request.to_ascii_lowercase().contains("authorization:"));
            let body = json!({"link": expected}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        assert_eq!(verified_room_link(&link, &site).unwrap(), id);
        worker.join().unwrap();
    }
}
