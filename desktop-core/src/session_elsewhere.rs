//! `sessions.elsewhere`: the signed-in person's uploaded Claude Code and
//! Codex sessions that are not on this computer.
//!
//! Cloud does not say which computer a session ran on in a way this one can
//! check, so a session counts as here when the tool has its file or the local
//! history has recorded it.

use crate::contract::session_elsewhere::{
    SessionElsewhere, SessionsElsewherePage, SessionsElsewhereParams,
};
use crate::session_continue::Homes;
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use ai_hist::{CatalogQuery, SessionStore, Source, StoreOptions};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

/// Pages read for one answer while every session on them is already here.
const MAX_PAGES: usize = 4;

pub async fn list(
    core: &Arc<Core>,
    request: SessionsElsewhereParams,
) -> Result<SessionsElsewherePage, RpcError> {
    let account = core.plugins.cloud.account().ok_or_else(|| {
        RpcError::new(
            ErrorKind::NotSignedIn,
            "Sign in to Agent Relay Cloud to see your sessions from other computers.",
        )
    })?;
    let mut cursor = request.cursor.filter(|cursor| !cursor.is_empty());
    let mut here: Option<HashSet<String>> = None;
    for page in 1.. {
        let mut path = format!(
            "/workspaces/{}/sessions?owner=me&metadata=deferred",
            segment(&account.workspace_id)
        );
        if let Some(cursor) = &cursor {
            path.push_str("&cursor=");
            path.push_str(&segment(cursor));
        }
        let response = core
            .plugins
            .cloud
            .request("GET", path, None)
            .await
            .map_err(refused)?;
        let items = response["items"].as_array().ok_or_else(|| {
            RpcError::new(
                ErrorKind::Internal,
                "Cloud returned an invalid session list.",
            )
        })?;
        let next = response["nextCursor"]
            .as_str()
            .filter(|next| !next.is_empty() && Some(*next) != cursor.as_deref())
            .map(str::to_string);
        if here.is_none() {
            let home = core.config.home.clone();
            here = Some(
                tokio::task::spawn_blocking(move || sessions_here(&home))
                    .await
                    .map_err(|_| {
                        RpcError::new(
                            ErrorKind::Internal,
                            "This computer's sessions could not be read.",
                        )
                    })?,
            );
        }
        let known = here.as_ref().expect("read above");
        let sessions: Vec<_> = items
            .iter()
            .filter_map(|item| session(item, account.user_id.as_deref()))
            .filter(|session| !known.contains(&session.session_id))
            .collect();
        if !sessions.is_empty() || next.is_none() || page >= MAX_PAGES {
            return Ok(SessionsElsewherePage {
                sessions,
                next_cursor: next,
            });
        }
        cursor = next;
    }
    unreachable!("the loop returns by its last page")
}

/// A listed session that can be continued. A server that does not know
/// `owner` lists everyone's, so the owner is checked here too.
fn session(item: &Value, user_id: Option<&str>) -> Option<SessionElsewhere> {
    let source = item["source"]
        .as_str()
        .filter(|source| matches!(*source, "claude" | "codex"))?;
    if let Some(user_id) = user_id {
        let owners = item["userIds"].as_array()?;
        if !owners.iter().any(|owner| owner.as_str() == Some(user_id)) {
            return None;
        }
    }
    let text = |name: &str| {
        item[name]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    Some(SessionElsewhere {
        session_id: text("sessionId")?,
        source: source.into(),
        title: text("title").or_else(|| text("taskTitle")),
        project: text("projectId"),
        last_active_ms: item["lastTs"]
            .as_str()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.timestamp_millis()),
    })
}

/// The ids of the Claude Code and Codex sessions this computer has, or had:
/// Claude Code deletes old files, and the history still knows them.
fn sessions_here(home: &Path) -> HashSet<String> {
    let mut ids = Homes::for_home(home).session_ids();
    let installs = std::fs::read_dir(home.join(".agentworkforce/probe"));
    for install in installs.into_iter().flatten().flatten() {
        let catalog = install.path().join("history.db");
        if !catalog.is_file() {
            continue;
        }
        let mut options = StoreOptions::default().db_path(&catalog);
        options.read_only = true;
        let Ok(store) = SessionStore::open(options) else {
            continue;
        };
        let mut query = CatalogQuery::default();
        query.sources = Some(vec![Source::Claude, Source::Codex]);
        ids.extend(
            store
                .sessions(query)
                .filter_map(|row| row.ok())
                .map(|row| row.session_id),
        );
    }
    ids
}

fn refused(error: CloudError) -> RpcError {
    match &error {
        CloudError::SignedOut | CloudError::Rejected => RpcError::new(
            ErrorKind::NotSignedIn,
            "Your Agent Relay sign-in expired. Sign in again to see your sessions from other computers.",
        ),
        // Control refuses a filter it does not know.
        CloudError::Status {
            status: 400 | 501, ..
        } => RpcError::new(
            ErrorKind::Conflict,
            "Your workspace's server does not list sessions from other computers yet.",
        ),
        _ => RpcError::cloud(&error),
    }
}

#[cfg(test)]
mod tests;
