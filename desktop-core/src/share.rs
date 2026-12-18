//! Terminal session sharing through the signed-in desktop core.
//! Received transcript text is untrusted; link tokens are never diagnostics.

use agent_relay_node::relay::cli;
mod create;
mod open;
mod output;
mod session;
mod transcript;
use clap::{Parser, Subcommand};
#[cfg(test)]
use output::{incomplete_notice, plain_event, safe_json_output, safe_plain_text, safe_plain_value};
use serde_json::{json, Value};
use session::selected_session;
#[cfg(test)]
use session::{session_from_whoami, session_parts};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[cfg(test)]
use transcript::transcript_pages;
use transcript::{link_token, transcript};

const SIGN_IN: &str = "Sign in with: agent-relay-probe setup --json --wait";
type ShareBinding = (String, String, String);

fn time_left(deadline: Option<Instant>, limit: Duration) -> Result<Duration, Failure> {
    let Some(deadline) = deadline else {
        return Ok(limit);
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Failure::new(
            "upload_timeout",
            "The 120-second upload deadline expired before a link was made.",
            7,
        ));
    }
    Ok(remaining.min(limit))
}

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
    /// Run only when your person asked to share this session. The link grants the full transcript to anyone with the link and an Agent Relay account. With --upload, a started create may finish up to 120 seconds after the upload deadline.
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
            "The signed-in site, workspace, or account changed. Run the command again.",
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

fn request(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    action: &str,
    fields: Value,
) -> Result<Value, Failure> {
    request_with_timeout(socket, binding, action, fields, Duration::from_secs(40))
}

fn request_with_timeout(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    action: &str,
    fields: Value,
    timeout: Duration,
) -> Result<Value, Failure> {
    let mut params = fields;
    params["action"] = json!(action);
    params["expectedSiteUrl"] = json!(binding.0);
    params["expectedWorkspaceId"] = json!(binding.1);
    params["expectedUserId"] = json!(binding.2);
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

fn status(
    socket: Option<&std::path::Path>,
    deadline: Option<Instant>,
) -> Result<ShareBinding, Failure> {
    let value = cli::call(
        socket,
        "account.status",
        json!({}),
        time_left(deadline, Duration::from_secs(40))?,
    )
    .map_err(|_| Failure::new("unavailable", "The Agent Relay core is unavailable.", 7))?;
    binding_from_status(&value)
}

fn binding_from_status(value: &Value) -> Result<ShareBinding, Failure> {
    if value["state"] != "signed_in" || value["needs_sign_in"] == true {
        return Err(Failure::new("sign_in_required", SIGN_IN, 3));
    }
    let (Some(site), Some(workspace)) =
        (value["site_url"].as_str(), value["workspace_id"].as_str())
    else {
        return Err(Failure::new("sign_in_required", SIGN_IN, 3));
    };
    let Some(user) = value["person"]["id"].as_str().filter(|id| !id.is_empty()) else {
        return Err(Failure::new(
            "account_identity_unavailable",
            "This signed-in account has no verified user ID. Sign out and sign in again before sharing a session.",
            5,
        ));
    };
    Ok((site.to_owned(), workspace.to_owned(), user.to_owned()))
}

fn execute(options: &Options) -> Result<Value, Failure> {
    let socket = options.socket.as_deref();
    let deadline = matches!(&options.command, Command::Create { upload: true, .. })
        .then(|| Instant::now() + create::UPLOAD_WAIT);
    let binding = status(socket, deadline)?;
    match &options.command {
        Command::Create {
            session,
            source,
            expires_in_days,
            upload,
        } => create::create(
            socket,
            &binding,
            session,
            source,
            *expires_in_days,
            *upload,
            deadline,
        ),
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
        Command::Open { link } => open::open(socket, &binding, link),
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
            output::print_success(&options, &value);
            0
        }
        Err(error) => {
            output::print_failure(&options, &error);
            error.exit
        }
    }
}

#[cfg(test)]
#[path = "share/tests.rs"]
mod tests;
