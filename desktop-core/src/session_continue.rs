//! `sessions.continue_here`: an uploaded Claude Code or Codex session,
//! written as a new session on this computer that the tool itself resumes.
//!
//! The copy has its own id, so two computers never append to one session.
//! It is built from the records the session's owner can download
//! (`GET …/reflex/sessions/:id/records`), not from the provider's file, which
//! is never uploaded.

mod claude;
mod codex;
mod conversation;
mod files;
#[cfg(test)]
mod tests;

use crate::contract::session_continue::{SessionContinueParams, SessionContinued};
use crate::history::acquisition::new_uuid;
use crate::session_locations::SessionResumeCommand;
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use conversation::{Conversation, Records};
pub(crate) use files::Homes;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A page holds up to 4 MiB of records, so this is several GiB: only a
/// server that never ends the list reaches it.
const MAX_PAGES: usize = 2_000;

/// The tools whose sessions can be rebuilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Claude,
    Codex,
}

/// Where the copy goes and what it says about itself.
struct Target<'a> {
    session_id: &'a str,
    cwd: &'a str,
    now_ms: i64,
}

pub async fn continue_here(
    core: &Arc<Core>,
    request: SessionContinueParams,
) -> Result<SessionContinued, RpcError> {
    let tool = match request.source.as_str() {
        "claude" => Tool::Claude,
        "codex" => Tool::Codex,
        _ => {
            return Err(RpcError::invalid_params(
                "Only Claude Code and Codex sessions can be continued on another computer.",
            ))
        }
    };
    let cwd = files::project_folder(&request.directory)?;
    let homes = files::Homes::from_environment()?;
    let account = core.plugins.cloud.account().ok_or_else(|| {
        RpcError::new(
            ErrorKind::NotSignedIn,
            "Sign in to Agent Relay Cloud to continue a session from another computer.",
        )
    })?;
    let path =
        crate::provider_methods::session_path_for(&account.workspace_id, &request.session_id)?;
    let records = download(core, &path, &request.source).await?;
    let original = request.session_id.trim().to_string();
    tokio::task::spawn_blocking(move || restore(tool, &original, records, &cwd, &homes))
        .await
        .map_err(|_| RpcError::new(ErrorKind::Internal, "The session could not be rebuilt."))?
}

/// Every stored record of the session. One that changed under the download
/// is read again from the start, once.
async fn download(core: &Arc<Core>, path: &str, source: &str) -> Result<Records, RpcError> {
    match download_once(core, path, source).await {
        Err(CloudError::Status { status: 409, .. }) => download_once(core, path, source).await,
        other => other,
    }
    .map_err(refused)
}

async fn download_once(core: &Arc<Core>, path: &str, source: &str) -> Result<Records, CloudError> {
    let mut records = Records::default();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = format!("{path}/records?source={}", segment(source));
        if let Some(cursor) = &cursor {
            query.push_str("&cursor=");
            query.push_str(&segment(cursor));
        }
        let page = core.plugins.cloud.request("GET", query, None).await?;
        let (Some(rows), true) = (page["records"].as_array(), page.get("nextCursor").is_some())
        else {
            return Err(CloudError::Unreachable);
        };
        records.add(rows);
        match page["nextCursor"].as_str() {
            None => return Ok(records),
            Some(next) if cursor.as_deref() == Some(next) => return Err(CloudError::Unreachable),
            Some(next) => cursor = Some(next.to_string()),
        }
    }
    Err(CloudError::Unreachable)
}

fn refused(error: CloudError) -> RpcError {
    match &error {
        CloudError::SignedOut | CloudError::Rejected => RpcError::new(
            ErrorKind::NotSignedIn,
            "Your Agent Relay sign-in expired. Sign in again to continue this session.",
        ),
        CloudError::Status { status: 403, .. } => RpcError::new(
            ErrorKind::Conflict,
            "Only the person who ran this session can continue it.",
        ),
        CloudError::Status { status: 404, .. } => RpcError::new(
            ErrorKind::NotFound,
            "This session has not been uploaded, or it was deleted.",
        ),
        CloudError::Status { status: 409, .. } => RpcError::new(
            ErrorKind::Conflict,
            "This session is still being written on the other computer. Try again in a moment.",
        ),
        CloudError::Status { status: 501, .. } => RpcError::new(
            ErrorKind::Conflict,
            "This session cannot be continued on another computer.",
        ),
        _ => RpcError::cloud(&error),
    }
}

/// Writes the copy and says how to open it.
fn restore(
    tool: Tool,
    original: &str,
    records: Records,
    cwd: &Path,
    homes: &files::Homes,
) -> Result<SessionContinued, RpcError> {
    let conversation = Conversation::from_records(records);
    if conversation.restored == 0 {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            "This session has no uploaded messages to continue from yet.",
        ));
    }
    let internal = |_| RpcError::new(ErrorKind::Internal, "The session could not be rebuilt.");
    let now_ms = chrono::Utc::now().timestamp_millis();
    let cwd_text = cwd.to_str().ok_or_else(|| {
        RpcError::invalid_params("The project folder's path cannot be written as text.")
    })?;
    let session_id = match tool {
        Tool::Claude => new_uuid(),
        Tool::Codex => codex::thread_id(now_ms),
    }
    .map_err(internal)?;
    let target = Target {
        session_id: &session_id,
        cwd: cwd_text,
        now_ms,
    };
    let (path, lines, executable, args): (PathBuf, Vec<Value>, &str, &str) = match tool {
        Tool::Claude => (
            homes.claude_session(cwd_text, &session_id)?,
            claude::lines(&conversation, original, &target).map_err(internal)?,
            "claude",
            "--resume",
        ),
        Tool::Codex => (
            homes.codex_session(&session_id, now_ms),
            codex::lines(&conversation, original, &target),
            "codex",
            "resume",
        ),
    };
    files::write_new(&path, &lines).map_err(|_| {
        RpcError::new(
            ErrorKind::Internal,
            format!("The session could not be saved for {executable} on this computer."),
        )
    })?;
    Ok(SessionContinued {
        command: SessionResumeCommand {
            executable: executable.into(),
            args: vec![args.into(), session_id.clone()],
            cwd: cwd_text.into(),
            environment: Some(homes.environment(tool)),
        },
        session_id,
        restored: conversation.restored,
        omitted: conversation.omitted,
        unfinished_calls: conversation.unfinished_calls,
    })
}
