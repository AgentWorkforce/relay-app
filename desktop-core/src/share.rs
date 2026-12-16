//! Terminal session sharing through the signed-in desktop core.
//! Received transcript text is untrusted; link tokens are never diagnostics.

use agent_relay_node::relay::cli;
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::PathBuf,
    time::{Duration, Instant},
};

const SIGN_IN: &str = "Sign in with: agent-relay-probe setup --json --wait";
const UPLOAD_WAIT: Duration = Duration::from_secs(120);
const CREATE_CALL_WAIT: Duration = Duration::from_secs(120);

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
        /// Include this one session for workspace uploads. Inclusion remains after revoke or timeout until explicitly excluded.
        #[arg(long)]
        upload: bool,
    },
    /// List links you created. Pass --cursor with nextCursor to read the next page.
    List {
        #[arg(long)]
        cursor: Option<String>,
    },
    Revoke {
        id: String,
    },
    /// Save a link and print its full transcript. Use - to read the link from stdin.
    Open {
        link: String,
    },
    /// List links saved by this account. Pass --cursor with nextCursor for another page.
    Received {
        #[arg(long)]
        cursor: Option<String>,
    },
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
        "unauthorized" | "sign_in_required" | "credential_refused" => {
            Failure::new("sign_in_required", SIGN_IN, 3)
        }
        "session_not_uploaded" => Failure::new(
            "session_not_uploaded",
            "The session must be uploaded first. Run sessions include --session <source:id>, or repeat share create with --upload.",
            4,
        ),
        "account_changed" => Failure::new(
            "account_changed",
            "The signed-in site or workspace changed. Run the command again.",
            5,
        ),
        "unverifiable_origin" => Failure::new(
            "unverifiable_origin",
            "The server could not verify this session origin.",
            5,
        ),
        "too_large" => Failure::new("too_large", "The session is too large to share.", 5),
        "share_not_available" => Failure::new(
            "share_not_available",
            "This shared transcript cannot be opened.",
            5,
        ),
        "share_unsupported" => Failure::new(
            "share_unsupported",
            "This site does not support transcript sharing.",
            5,
        ),
        "session_shares_unavailable" => Failure::new(
            "session_shares_unavailable",
            "Share is temporarily unavailable on this site.",
            7,
        ),
        "rate_limited" => Failure::new(
            "rate_limited",
            "Too many Share requests. Try again later.",
            7,
        ),
        "workspace_not_verified" => Failure::new(
            "workspace_not_verified",
            "The server could not verify this workspace.",
            5,
        ),
        "not_session_owner" | "access_refused" => Failure::new(
            "access_refused",
            "The signed-in account cannot share this session.",
            5,
        ),
        "share_expired" | "share_revoked" | "share_gone" | "not_found" => Failure::new(
            "share_gone",
            "This share is unavailable, expired, or revoked.",
            6,
        ),
        "session_changing" => Failure::new(
            "session_changing",
            "The session changed while its transcript was being read.",
            7,
        ),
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
            && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            result.push(c);
        }
    }
    result
}

/// Escape bidirectional formatting in terminal JSON without changing the
/// value an agent receives after parsing it.
fn safe_json_output(value: &Value) -> String {
    let serialized = value.to_string();
    let mut result = String::with_capacity(serialized.len());
    for character in serialized.chars() {
        if matches!(character, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            result.push_str(&format!("\\u{:04x}", character as u32));
        } else {
            result.push(character);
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

fn incomplete_notice(reason: &str) -> &'static str {
    match reason {
        "session_partial" => "This transcript is incomplete because the session upload is partial.",
        "session_partial_unbounded" => {
            "This transcript is incomplete because the session upload has an unbounded gap."
        }
        _ => "This transcript is incomplete.",
    }
}

fn plain_event(event: &Value) -> Option<String> {
    let speaker = event["actorName"]
        .as_str()
        .or_else(|| event["actorRole"].as_str())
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
    binding: &(String, String),
    action: &str,
    fields: Value,
) -> Result<Value, Failure> {
    request_with_timeout(socket, binding, action, fields, Duration::from_secs(40))
}

fn request_with_timeout(
    socket: Option<&std::path::Path>,
    binding: &(String, String),
    action: &str,
    fields: Value,
    timeout: Duration,
) -> Result<Value, Failure> {
    let mut params = fields;
    params["action"] = json!(action);
    params["expectedSiteUrl"] = json!(binding.0);
    params["expectedWorkspaceId"] = json!(binding.1);
    let value = cli::call(socket, "share.call", params, timeout)
        .map_err(|_| Failure::new("unavailable", "The Agent Relay core is unavailable.", 7))?;
    if value["ok"] != true {
        return Err(request_failure(action, &value));
    }
    Ok(value["data"].clone())
}

fn request_failure(action: &str, value: &Value) -> Failure {
    if action == "create" && value["code"] == "not_found" {
        Failure::new(
            "access_refused",
            "The signed-in workspace cannot create this share.",
            5,
        )
    } else {
        fail(value["code"].as_str().unwrap_or("unavailable"))
    }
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
    let (source, id) = session_parts(session, requested_source)?;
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
    let lookup_deadline = Instant::now() + Duration::from_secs(120);
    for _ in 0..1000 {
        let remaining = lookup_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Failure::new(
                "session_lookup_timeout",
                "Local session lookup did not finish within 120 seconds.",
                7,
            ));
        }
        let rows = cli::call(
            socket,
            "uploader.sessions.query",
            json!({"query":format!("id:\"{search_id}\""),"limit":100,"cursor":cursor}),
            remaining.min(Duration::from_secs(40)),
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

fn session_parts(
    session: String,
    requested_source: Option<String>,
) -> Result<(Option<String>, String), Failure> {
    if session.contains(':') && requested_source.is_some() {
        return Err(Failure::new(
            "session_required",
            "Pass either --session <source:id> or --session <id> with --source, not both source forms.",
            2,
        ));
    }
    let (source, id) = if let Some((source, id)) = session.split_once(':') {
        (Some(source.to_owned()), id.to_owned())
    } else {
        (requested_source, session)
    };
    Ok((source, id))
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
    session_from_whoami(&value)
}

fn session_from_whoami(value: &Value) -> Option<String> {
    value["data"]["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn link_token(link: &str, origins: &[String]) -> Result<String, Failure> {
    let parsed = url::Url::parse(link)
        .map_err(|_| Failure::new("invalid_link", "Pass a full Share link.", 2))?;
    if !origins.iter().any(|origin| {
        url::Url::parse(origin).ok().is_some_and(|own| {
            own.path() == "/"
                && own.query().is_none()
                && own.fragment().is_none()
                && own.username().is_empty()
                && own.password().is_none()
                && parsed.origin() == own.origin()
        })
    }) {
        return Err(Failure::new(
            "wrong_site",
            format!(
                "The signed-in site does not accept Share links from {}. Sign in to that site's account to open it.",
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
        let mut upload_state: Option<Value> = None;
        let mut incomplete: Option<Value> = None;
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
            if upload_state.is_none() {
                upload_state = page.get("uploadState").cloned();
            }
            if incomplete.is_none() {
                incomplete = page.get("incomplete").cloned();
            }
            let Some(rows) = page["events"].as_array() else {
                return Err(fail("unavailable"));
            };
            events.extend(rows.iter().cloned());
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                return Ok(
                    json!({"untrusted":true,"label":"Untrusted text from another person", "events":events,
                    "uploadState":upload_state,"incomplete":incomplete,
                    "mayStillBeUpdating":upload_state.as_ref().is_none_or(|s| s == "unknown")}),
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

fn transcript(
    socket: Option<&std::path::Path>,
    binding: &(String, String),
    id: &str,
) -> Result<Value, Failure> {
    transcript_pages(|cursor| {
        request(
            socket,
            binding,
            "events",
            json!({"shareId":id,"cursor":cursor}),
        )
    })
}

fn execute(options: &Options) -> Result<Value, Failure> {
    let socket = options.socket.as_deref();
    let binding = status(socket)?;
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
            if state != "uploaded" {
                if !upload {
                    return Err(Failure::new(
                        "session_not_uploaded",
                        format!(
                            "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
                        ),
                        4,
                    ));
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
                    if state == "uploaded" {
                        break;
                    }
                }
                if state != "uploaded" {
                    return Err(Failure::new(
                        "upload_timeout",
                        if state == "waiting" {
                            "The session is still in the organization's upload hold after 120 seconds. It remains included for workspace uploads until explicitly excluded; no link was made."
                        } else {
                            "The session upload did not finish within 120 seconds. It remains included for workspace uploads until explicitly excluded; no link was made."
                        },
                        7,
                    ));
                }
            }
            let created = loop {
                if deadline.is_some_and(|until| Instant::now() >= until) {
                    return Err(Failure::new(
                        "upload_timeout",
                        "The uploaded session was not readable within 120 seconds. This session remains included for workspace uploads until explicitly excluded, even if no link was made.",
                        7,
                    ));
                }
                match request_with_timeout(
                    socket,
                    &binding,
                    "create",
                    json!({"sessionId":id,"source":source,"expiresInDays":expires_in_days}),
                    CREATE_CALL_WAIT,
                ) {
                    Ok(value) => break value,
                    Err(error) if *upload && error.code == "session_not_uploaded" => {
                        let remaining = deadline
                            .expect("--upload sets a deadline")
                            .saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(Failure::new(
                                "upload_timeout",
                                "The uploaded session was not readable within 120 seconds. This session remains included for workspace uploads until explicitly excluded, even if no link was made.",
                                7,
                            ));
                        }
                        std::thread::sleep(remaining.min(Duration::from_secs(2)));
                    }
                    Err(error) if error.code == "session_not_uploaded" => {
                        return Err(Failure::new(
                            "session_not_uploaded",
                            format!(
                                "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
                            ),
                            4,
                        ));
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
                "uploadedForShare":uploaded_for_share,"uploadRequested":upload,
                "uploadInclusionPersistsAfterRevokeOrTimeout":uploaded_for_share}),
            )
        }
        Command::List { cursor } => request(socket, &binding, "list", json!({"cursor":cursor})),
        Command::Revoke { id } => {
            request(socket, &binding, "revoke", json!({"shareId":id}))?;
            Ok(json!({"revoked":true,"id":id}))
        }
        Command::Received { cursor } => {
            let mut received = request(socket, &binding, "received", json!({"cursor":cursor}))?;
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
            let capabilities = request(socket, &binding, "capabilities", json!({}))?;
            let origins: Vec<String> = capabilities["capabilities"]["session_share_link_origins"]
                .as_array()
                .ok_or_else(|| fail("unavailable"))?
                .iter()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect();
            let token = link_token(&link, &origins)?;
            let claimed = request(socket, &binding, "claim", json!({"token":token}))?;
            let id = claimed["received"]["id"]
                .as_str()
                .ok_or_else(|| fail("unavailable"))?;
            let mut result = transcript(socket, &binding, id)?;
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
                println!("{}", safe_json_output(&value));
            } else if let Command::Create { .. } = options.command {
                println!("{}", value["url"].as_str().unwrap_or(""));
                println!("Exposes: full transcript");
                println!("Can open: anyone with the link and an Agent Relay account");
                println!(
                    "Expires: {}",
                    value["expiresAt"].as_str().unwrap_or("unknown")
                );
                if value["uploadedForShare"] == true {
                    println!(
                        "This session remains included for workspace uploads after link revoke or timeout until explicitly excluded."
                    );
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
                if let Some(reason) = value["incomplete"]["reason"].as_str() {
                    println!("{}", incomplete_notice(reason));
                }
            } else {
                if let Command::Received { .. } = options.command {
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
                    safe_json_output(&json!({"error":{"code":error.code,"message":error.message}}))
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
    fn calling_session_reads_the_wrapped_whoami_answer() {
        assert_eq!(
            session_from_whoami(&json!({"ok":true,"data":{"session_id":"fixture-session"}})),
            Some("fixture-session".into())
        );
    }
    #[test]
    fn conflicting_session_source_forms_are_refused() {
        assert_eq!(
            session_parts("codex:abc".into(), Some("claude".into()))
                .unwrap_err()
                .code,
            "session_required"
        );
        assert_eq!(
            session_parts("codex:abc".into(), None).unwrap(),
            (Some("codex".into()), "abc".into())
        );
    }
    #[test]
    fn saved_transcript_refusal_has_a_permanent_exit_code() {
        let error = fail("share_not_available");
        assert_eq!(error.code, "share_not_available");
        assert_eq!(error.exit, 5);
        assert!(!error.message.contains("retry"));
        assert_eq!(fail("share_unsupported").exit, 5);
        assert_eq!(fail("session_shares_unavailable").exit, 7);
    }
    #[test]
    fn create_not_found_is_not_reported_as_an_expired_link() {
        let failure = request_failure("create", &json!({"ok":false,"code":"not_found"}));
        assert_eq!(failure.code, "access_refused");
        assert_eq!(failure.exit, 5);
        assert_eq!(
            request_failure("claim", &json!({"ok":false,"code":"rate_limited"})).code,
            "rate_limited"
        );
    }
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
        assert_eq!(
            plain_event(
                &json!({"actorName":"Person\u{1b}[31m","actorRole":"user","content":"hello"})
            )
            .as_deref(),
            Some("Person: hello")
        );
    }
    #[test]
    fn json_escapes_bidirectional_controls_without_changing_parsed_text() {
        let value = json!({"content":"a\u{202e}b\u{1b}"});
        let output = safe_json_output(&value);
        assert!(output.contains("\\u202e"));
        assert!(!output.contains('\u{202e}'));
        assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), value);
    }
    #[test]
    fn refuses_foreign_site_before_token_is_used() {
        let error = link_token(
            &format!("https://elsewhere.example/cloud/shared/{}", "a".repeat(43)),
            &["https://own.example".into()],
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
            link_token(
                created["url"].as_str().unwrap(),
                &["https://relay.example".into()]
            )
            .unwrap(),
            token
        );
    }

    #[test]
    fn accepts_a_dashboard_alias_advertised_by_the_signed_in_site() {
        let token = "b".repeat(43);
        let link = format!("https://dashboard.example/cloud/shared/{token}");
        let origins = vec![
            "https://api.example".into(),
            "https://dashboard.example".into(),
        ];
        assert_eq!(link_token(&link, &origins).unwrap(), token);
        assert_eq!(
            link_token(&link, &["https://api.example".into()])
                .unwrap_err()
                .code,
            "wrong_site"
        );
    }

    #[test]
    fn changed_page_restarts_without_mixing_transcripts() {
        let mut calls = 0;
        let result = transcript_pages(|cursor| {
            calls += 1;
            match (calls, cursor.as_deref()) {
                (1, None) => Ok(json!({"events":[{"content":"old"}],"nextCursor":"next"})),
                (2, Some("next")) => Err(fail("session_changing")),
                (3, None) => Ok(json!({"events":[{"content":"new"}],"nextCursor":null})),
                _ => panic!("unexpected page"),
            }
        })
        .unwrap();
        assert_eq!(result["events"], json!([{"content":"new"}]));
        assert_eq!(calls, 3);
    }

    #[test]
    fn incomplete_reason_is_retained_across_pages() {
        let mut calls = 0;
        let result = transcript_pages(|cursor| {
            calls += 1;
            Ok(match (calls, cursor.as_deref()) {
                (1, None) => {
                    json!({"events":[{"content":"first"}],"nextCursor":"next","uploadState":"unknown","incomplete":{"reason":"session_partial"}})
                }
                (2, Some("next")) => {
                    json!({"events":[{"content":"second"}],"nextCursor":null,"uploadState":"unknown"})
                }
                _ => panic!("unexpected page"),
            })
        })
        .unwrap();
        assert_eq!(
            result["events"],
            json!([{"content":"first"},{"content":"second"}])
        );
        assert_eq!(result["incomplete"]["reason"], "session_partial");
        assert!(incomplete_notice("session_partial").contains("incomplete"));
    }
}
