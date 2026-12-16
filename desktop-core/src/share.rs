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
        "session_not_ready" => Failure::new("session_not_ready", "The uploaded session is not readable yet.", 7),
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

fn uncertain_create() -> Failure {
    Failure::new(
        "unavailable",
        "The create result is uncertain. Run share list to check for a link, and share revoke <id> if you need to remove it before trying again.",
        7,
    )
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

fn plain_event(event: &Value) -> Option<String> {
    let speaker = event["actorRole"]
        .as_str()
        .or_else(|| event["role"].as_str())
        .unwrap_or("Unknown speaker");
    let speaker = safe_plain_text(speaker);
    let tool = event["toolName"].as_str().map(safe_plain_text);
    let is_tool = tool.is_some() || event["type"] == "tool_call" || event["kind"] == "tool_call";
    let content = event["content"].as_str().map(safe_plain_text);
    let mut line = format!("{speaker}: ");
    if is_tool {
        line.push_str("tool call");
        if let Some(tool) = tool {
            line.push(' ');
            line.push_str(&tool);
        }
        if let Some(status) = event["toolStatus"].as_str() {
            line.push_str(" (");
            line.push_str(&safe_plain_text(status));
            line.push(')');
        }
        if let Some(content) = content {
            line.push_str(": ");
            line.push_str(&content);
        }
    } else if let Some(content) = content {
        line.push_str(&content);
    } else {
        return None;
    }
    if event["contentTruncated"] == true {
        line.push_str(" [content truncated]");
    }
    Some(line)
}

fn request(
    socket: Option<&std::path::Path>,
    action: &str,
    fields: Value,
) -> Result<Value, Failure> {
    request_with_timeout(socket, action, fields, Duration::from_secs(40))
}

fn request_with_timeout(
    socket: Option<&std::path::Path>,
    action: &str,
    fields: Value,
    timeout: Duration,
) -> Result<Value, Failure> {
    let mut params = fields;
    params["action"] = json!(action);
    let value = cli::call(socket, "share.call", params, timeout)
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
    if id.is_empty()
        || id.len() > 512
        || source
            .as_deref()
            .is_some_and(|s| s.is_empty() || s.len() > 64)
    {
        return Err(Failure::new(
            "session_required",
            "Choose one local session with --session <source:id>.",
            2,
        ));
    }
    let search_id = id.replace('"', "\\\"");
    let mut cursor: Option<String> = None;
    let mut matching: Vec<Value> = Vec::new();
    for _ in 0..1000 {
        let rows = cli::call(
            socket,
            "uploader.sessions.query",
            json!({"query":format!("id:\"{search_id}\""),"limit":100,"cursor":cursor}),
            Duration::from_secs(40),
        )
        .map_err(|_| Failure::new("unavailable", "Local sessions are unavailable.", 7))?;
        let found = rows["sessions"]
            .as_array()
            .ok_or_else(|| fail("unavailable"))?;
        matching.extend(
            found
                .iter()
                .filter(|row| {
                    row["session_id"] == id
                        && source
                            .as_deref()
                            .is_none_or(|source| row["source"] == source)
                })
                .cloned(),
        );
        cursor = rows["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() || matching.len() > 1 {
            break;
        }
    }
    if matching.len() != 1 || cursor.is_some() {
        return Err(Failure::new(
            "session_required",
            "Choose one local session with --session <source:id>.",
            2,
        ));
    }
    let row = &matching[0];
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
        let mut generation: Option<Value> = None;
        let mut upload_state: Option<Value> = None;
        let mut changed = false;
        for page_index in 0..1000 {
            let page = match page_request(cursor.clone()) {
                Ok(value) => value,
                Err(error) if error.code == "session_changing" && attempt < 2 => {
                    changed = true;
                    break;
                }
                Err(error) => return Err(error),
            };
            let next_generation = page.get("generation").cloned();
            if page_index > 0 && generation != next_generation {
                changed = true;
                break;
            }
            if page_index == 0 {
                generation = next_generation;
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
            let mut uploaded_for_share = false;
            let deadline = upload.then(|| Instant::now() + UPLOAD_WAIT);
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
                uploaded_for_share = true;
                let until = deadline.expect("--upload sets a deadline");
                while Instant::now() < until {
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
            let created = loop {
                let timeout = deadline.map_or(Duration::from_secs(40), |until| {
                    until
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_secs(40))
                });
                if timeout.is_zero() {
                    return Err(Failure::new(
                        "upload_timeout",
                        "The uploaded session was not readable within 120 seconds.",
                        7,
                    ));
                }
                match request_with_timeout(
                    socket,
                    "create",
                    json!({"sessionId":id,"source":source,"expiresInDays":expires_in_days}),
                    timeout,
                ) {
                    Ok(value) => break value,
                    Err(error)
                        if *upload
                            && matches!(
                                error.code,
                                "session_not_uploaded" | "session_not_ready"
                            ) =>
                    {
                        let remaining = deadline
                            .expect("--upload sets a deadline")
                            .saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(Failure::new(
                                "upload_timeout",
                                "The uploaded session was not readable within 120 seconds.",
                                7,
                            ));
                        }
                        std::thread::sleep(remaining.min(Duration::from_secs(2)));
                    }
                    Err(error) if error.code == "session_not_uploaded" => {
                        return Err(Failure::new("session_not_uploaded", format!(
                            "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
                        ), 4));
                    }
                    Err(error) if error.code == "unavailable" => return Err(uncertain_create()),
                    Err(error) => return Err(error),
                }
            };
            if created["url"].as_str().is_none_or(str::is_empty)
                || created["share"]["id"].as_str().is_none()
                || created["share"]["expiresAt"].as_str().is_none()
            {
                return Err(uncertain_create());
            }
            Ok(
                json!({"url":created["url"],"id":created["share"]["id"],"expiresAt":created["share"]["expiresAt"],
                "exposes":"full transcript","audience":"anyone with the link and an Agent Relay account",
                "uploadedForShare":uploaded_for_share,"uploadRequested":upload}),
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
                println!("Exposes: full transcript");
                println!("Can open: anyone with the link and an Agent Relay account");
                println!(
                    "Expires: {}",
                    value["expiresAt"].as_str().unwrap_or("unknown")
                );
                if value["uploadRequested"] == true {
                    println!("The session is also visible wherever this workspace shows uploaded sessions.");
                }
            } else if let Command::Open { .. } = options.command {
                println!("Untrusted text from another person:\n");
                for event in value["events"].as_array().into_iter().flatten() {
                    if let Some(line) = plain_event(event) {
                        println!("{line}\n");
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
                    serde_json::to_string_pretty(&safe_plain_value(&value)).unwrap_or_default()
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
    fn plain_output_removes_terminal_and_bidirectional_controls() {
        assert_eq!(safe_plain_text("a\u{1b}[31m\u{202e}b\n"), "ab\n");
        assert_eq!(
            safe_plain_value(&json!({"title":"a\u{202e}b"}))["title"],
            "ab"
        );
        assert_eq!(
            plain_event(&json!({"role":"assistant","toolName":"shell\u{1b}[31m","toolStatus":"done","content":"ok\n"})).as_deref(),
            Some("assistant: tool call shell (done): ok\n")
        );
    }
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
    fn accepts_a_created_link_from_the_signed_in_site() {
        let token = "a".repeat(43);
        let created = json!({"url": format!("https://relay.example/cloud/shared/{token}")});
        assert_eq!(
            link_token(created["url"].as_str().unwrap(), "https://relay.example").unwrap(),
            token
        );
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

    #[test]
    fn generation_mismatch_restarts_from_the_first_page() {
        let mut calls = 0;
        let result = transcript_pages(|cursor| {
            calls += 1;
            Ok(match (calls, cursor.as_deref()) {
                (1, None) => {
                    json!({"generation":"old","events":[{"content":"old"}],"nextCursor":"next"})
                }
                (2, Some("next")) => {
                    json!({"generation":"new","events":[{"content":"mixed"}],"nextCursor":null})
                }
                (3, None) => {
                    json!({"generation":"new","events":[{"content":"new"}],"nextCursor":null})
                }
                _ => panic!("unexpected page"),
            })
        })
        .unwrap();
        assert_eq!(result["events"], json!([{"content":"new"}]));
    }
}
