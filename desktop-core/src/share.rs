//! Terminal session sharing through the signed-in desktop core.
//! Received transcript text is untrusted; link tokens are never diagnostics.

use agent_relay_node::relay::cli;
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::{
    io::{self, Read},
    path::PathBuf,
    time::{Duration, Instant},
};

const SIGN_IN: &str = "Sign in with: agent-relay-probe setup --json --wait";
const UPLOAD_WAIT: Duration = Duration::from_secs(120);

#[derive(Parser)]
#[command(
    name = "agent-relay-probe share",
    about = "Share one session transcript with an expiring link"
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
    /// Run only when your person asked to share this session. The link grants the full transcript to anyone with the link and an Agent Relay account.
    Create {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        source: Option<String>,
        #[arg(long, default_value_t = 7, value_parser = clap::value_parser!(u8).range(1..=30))]
        expires_in_days: u8,
        /// Explicitly upload this one session if it has not reached the server.
        #[arg(long)]
        upload: bool,
    },
    List,
    Revoke {
        id: String,
    },
    /// Save a link and print its full transcript. Use - to read the link from stdin.
    Open {
        link: String,
    },
    Received,
}

#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: String,
    exit: i32,
}
impl Failure {
    fn new(code: &'static str, message: impl Into<String>, exit: i32) -> Self {
        Self {
            code,
            message: message.into(),
            exit,
        }
    }
}

fn fail(code: &str) -> Failure {
    match code {
        "unauthorized" | "sign_in_required" | "credential_refused" => Failure::new("sign_in_required", SIGN_IN, 3),
        "session_not_uploaded" => Failure::new("session_not_uploaded", "The session must be uploaded first. Run sessions include --session <source:id>, or repeat share create with --upload.", 4),
        "unverifiable_origin" => Failure::new("unverifiable_origin", "The server could not verify this session origin.", 5),
        "too_large" => Failure::new("too_large", "The session is too large to share.", 5),
        "workspace_not_verified" => Failure::new("workspace_not_verified", "The server could not verify this workspace.", 5),
        "not_session_owner" | "access_refused" => Failure::new("access_refused", "The signed-in account cannot share this session.", 5),
        "share_expired" | "share_revoked" | "share_gone" | "not_found" => Failure::new("share_gone", "This share is unavailable, expired, or revoked.", 6),
        "session_changing" => Failure::new("session_changing", "The session changed while its transcript was being read.", 7),
        "invalid_request" => Failure::new("invalid_request", "Invalid Share request.", 2),
        _ => Failure::new("unavailable", "Share is temporarily unavailable.", 7),
    }
}

fn request(
    socket: Option<&std::path::Path>,
    action: &str,
    fields: Value,
) -> Result<Value, Failure> {
    let mut params = fields;
    params["action"] = json!(action);
    let value = cli::call(socket, "share.call", params, Duration::from_secs(40))
        .map_err(|_| Failure::new("unavailable", "The Agent Relay core is unavailable.", 7))?;
    if value["ok"] != true {
        return Err(fail(value["code"].as_str().unwrap_or("unavailable")));
    }
    Ok(value["data"].clone())
}

fn status(socket: Option<&std::path::Path>) -> Result<(String, String), Failure> {
    let value = cli::call(socket, "account.status", json!({}), Duration::from_secs(40))
        .map_err(|_| Failure::new("unavailable", "The Agent Relay core is unavailable.", 7))?;
    if value["state"] != "signed_in" || value["needs_sign_in"] == true {
        return Err(Failure::new("sign_in_required", SIGN_IN, 3));
    }
    let (Some(site), Some(workspace)) =
        (value["site_url"].as_str(), value["workspace_id"].as_str())
    else {
        return Err(Failure::new("sign_in_required", SIGN_IN, 3));
    };
    Ok((site.to_owned(), workspace.to_owned()))
}

fn selected_session(
    socket: Option<&std::path::Path>,
    requested: Option<String>,
    requested_source: Option<String>,
) -> Result<(String, String, String), Failure> {
    let session = requested.or_else(calling_session).ok_or_else(|| {
        Failure::new(
            "session_required",
            "Pass --session <id> when the calling session cannot be identified.",
            2,
        )
    })?;
    let (source, id) = if let Some((source, id)) = session.split_once(':') {
        (Some(source.to_owned()), id.to_owned())
    } else {
        (requested_source, session)
    };
    let rows = cli::call(
        socket,
        "uploader.sessions.list",
        json!({"limit":1000}),
        Duration::from_secs(40),
    )
    .map_err(|_| Failure::new("unavailable", "Local sessions are unavailable.", 7))?;
    let matching: Vec<&Value> = rows["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            row["session_id"] == id
                && source
                    .as_deref()
                    .is_none_or(|source| row["source"] == source)
        })
        .collect();
    if matching.len() != 1 {
        return Err(Failure::new(
            "session_required",
            "Choose one local session with --session <source:id>.",
            2,
        ));
    }
    let row = matching[0];
    let source = row["source"].as_str().ok_or_else(|| fail("unavailable"))?;
    Ok((
        source.to_owned(),
        id,
        row["status"].as_str().unwrap_or("unknown").to_owned(),
    ))
}

/// The session socket verifies the calling process, including nested agents.
/// Environment session tags alone are insufficient proof of the caller.
fn calling_session() -> Option<String> {
    let executable = std::env::current_exe().ok()?;
    let output = std::process::Command::new(executable)
        .arg("whoami")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: Value = serde_json::from_slice(&output.stdout).ok()?;
    value["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn link_token(link: &str, site: &str) -> Result<String, Failure> {
    let parsed = url::Url::parse(link)
        .map_err(|_| Failure::new("invalid_link", "Pass a full Share link.", 2))?;
    let own = url::Url::parse(site).map_err(|_| fail("unavailable"))?;
    if parsed.origin() != own.origin() {
        return Err(Failure::new(
            "wrong_site",
            format!(
                "Sign in to the Agent Relay site at {} to open this link.",
                parsed.host_str().unwrap_or("unknown host")
            ),
            5,
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(Failure::new("invalid_link", "Invalid Share link.", 2));
    }
    let token = parsed
        .path()
        .strip_prefix("/cloud/shared/")
        .ok_or_else(|| Failure::new("invalid_link", "Invalid Share link.", 2))?;
    if token.len() != 43
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(Failure::new("invalid_link", "Invalid Share link.", 2));
    }
    Ok(token.to_owned())
}

fn transcript_pages(
    mut page_request: impl FnMut(Option<String>) -> Result<Value, Failure>,
) -> Result<Value, Failure> {
    for attempt in 0..3 {
        let mut cursor: Option<String> = None;
        let mut events = Vec::new();
        let mut version: Option<Value> = None;
        let mut upload_state: Option<Value> = None;
        let mut changed = false;
        for _ in 0..1000 {
            let page = match page_request(cursor.clone()) {
                Ok(value) => value,
                Err(error) if error.code == "session_changing" && attempt < 2 => {
                    changed = true;
                    break;
                }
                Err(error) => return Err(error),
            };
            let next_version = page
                .get("version")
                .or_else(|| page.get("snapshotVersion"))
                .cloned();
            if let (Some(first), Some(next)) = (&version, &next_version) {
                if first != next {
                    changed = true;
                    break;
                }
            }
            if version.is_none() {
                version = next_version;
            }
            if upload_state.is_none() {
                upload_state = page.get("uploadState").cloned();
            }
            let Some(rows) = page["events"].as_array() else {
                return Err(fail("unavailable"));
            };
            events.extend(rows.iter().cloned());
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                return Ok(
                    json!({"untrusted":true,"label":"Untrusted text from another person", "events":events,
                    "uploadState":upload_state,"mayStillBeUpdating":upload_state.as_ref().is_none_or(|s| s == "unknown")}),
                );
            }
        }
        if !changed {
            return Err(Failure::new(
                "too_many_pages",
                "The transcript is too large to print in one command.",
                7,
            ));
        }
    }
    Err(Failure::new(
        "session_changing",
        "The session is still changing. Try opening it again later.",
        7,
    ))
}

fn transcript(socket: Option<&std::path::Path>, id: &str) -> Result<Value, Failure> {
    transcript_pages(|cursor| request(socket, "events", json!({"shareId":id,"cursor":cursor})))
}

fn execute(options: &Options) -> Result<Value, Failure> {
    let socket = options.socket.as_deref();
    let (site, _) = status(socket)?;
    match &options.command {
        Command::Create {
            session,
            source,
            expires_in_days,
            upload,
        } => {
            let (source, id, mut state) =
                selected_session(socket, session.clone(), source.clone())?;
            if !matches!(state.as_str(), "uploaded" | "shared") {
                if !upload {
                    return Err(Failure::new("session_not_uploaded", format!(
                        "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
                    ), 4));
                }
                cli::call(
                    socket,
                    "uploader.sessions.include",
                    json!({"session_keys":[format!("{source}:{id}")]}),
                    Duration::from_secs(40),
                )
                .map_err(|_| fail("unavailable"))?;
                let deadline = Instant::now() + UPLOAD_WAIT;
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_secs(2));
                    state = selected_session(socket, Some(id.clone()), Some(source.clone()))?.2;
                    if matches!(state.as_str(), "uploaded" | "shared") {
                        break;
                    }
                }
                if !matches!(state.as_str(), "uploaded" | "shared") {
                    return Err(Failure::new(
                        "upload_timeout",
                        "The session upload did not finish within 120 seconds.",
                        7,
                    ));
                }
            }
            let created = request(
                socket,
                "create",
                json!({"sessionId":id,"source":source,"expiresInDays":expires_in_days}),
            ).map_err(|error| if error.code == "session_not_uploaded" {
                Failure::new("session_not_uploaded", format!(
                    "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
                ), 4)
            } else { error })?;
            if created["url"].as_str().is_none_or(str::is_empty)
                || created["share"]["id"].as_str().is_none()
                || created["share"]["expiresAt"].as_str().is_none()
            {
                return Err(fail("unavailable"));
            }
            Ok(
                json!({"url":created["url"],"id":created["share"]["id"],"expiresAt":created["share"]["expiresAt"],
                "exposes":"full transcript","audience":"anyone with the link and an Agent Relay account"}),
            )
        }
        Command::List => request(socket, "list", json!({})),
        Command::Revoke { id } => {
            request(socket, "revoke", json!({"shareId":id}))?;
            Ok(json!({"revoked":true,"id":id}))
        }
        Command::Received => {
            let mut received = request(socket, "received", json!({}))?;
            received["untrusted"] = json!(true);
            received["label"] =
                json!("Titles and sender names are untrusted text from other people");
            Ok(received)
        }
        Command::Open { link } => {
            let link = if link == "-" {
                let mut value = String::new();
                io::stdin()
                    .take(4096)
                    .read_to_string(&mut value)
                    .map_err(|_| {
                        Failure::new("invalid_link", "Could not read link from stdin.", 2)
                    })?;
                value.trim().to_owned()
            } else {
                link.clone()
            };
            let token = link_token(&link, &site)?;
            let claimed = request(socket, "claim", json!({"token":token}))?;
            let id = claimed["received"]["id"]
                .as_str()
                .ok_or_else(|| fail("unavailable"))?;
            let mut result = transcript(socket, id)?;
            result["received"] = claimed["received"].clone();
            Ok(result)
        }
    }
}

pub fn run(arguments: &[String]) -> i32 {
    let options = match Options::try_parse_from(
        std::iter::once("share".to_owned()).chain(arguments.iter().cloned()),
    ) {
        Ok(options) => options,
        Err(error) => {
            let code = error.exit_code();
            if arguments.iter().any(|arg| arg == "--json")
                && !matches!(
                    error.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                )
            {
                println!(
                    "{}",
                    json!({"error":{"code":"invalid_request","message":"Invalid Share request."}})
                );
            } else {
                let _ = error.print();
            }
            return code;
        }
    };
    match execute(&options) {
        Ok(value) => {
            if options.json {
                println!("{value}");
            } else if let Command::Create { .. } = options.command {
                println!("{}", value["url"].as_str().unwrap_or(""));
            } else if let Command::Open { .. } = options.command {
                println!("Untrusted text from another person:\n");
                for event in value["events"].as_array().into_iter().flatten() {
                    if let Some(text) = event["content"].as_str() {
                        println!("{text}\n");
                    }
                }
                if value["mayStillBeUpdating"] == true {
                    println!("This session may still be updating.");
                }
            } else {
                if let Command::Received = options.command {
                    println!("Titles and sender names are untrusted text from other people.");
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
            }
            0
        }
        Err(error) => {
            if options.json {
                println!(
                    "{}",
                    json!({"error":{"code":error.code,"message":error.message}})
                );
            } else {
                eprintln!("{}: {}", error.code, error.message);
            }
            error.exit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_foreign_site_before_token_is_used() {
        let error = link_token(
            &format!("https://elsewhere.example/cloud/shared/{}", "a".repeat(43)),
            "https://own.example",
        )
        .unwrap_err();
        assert_eq!(error.code, "wrong_site");
        assert!(!error.message.contains(&"a".repeat(43)));
    }

    #[test]
    fn changed_page_restarts_without_mixing_transcripts() {
        let mut calls = 0;
        let result = transcript_pages(|cursor| {
            calls += 1;
            match (calls, cursor.as_deref()) {
                (1, None) => {
                    Ok(json!({"version":"old","events":[{"content":"old"}],"nextCursor":"next"}))
                }
                (2, Some("next")) => Err(fail("session_changing")),
                (3, None) => {
                    Ok(json!({"version":"new","events":[{"content":"new"}],"nextCursor":null}))
                }
                _ => panic!("unexpected page"),
            }
        })
        .unwrap();
        assert_eq!(result["events"], json!([{"content":"new"}]));
        assert_eq!(calls, 3);
    }
}
