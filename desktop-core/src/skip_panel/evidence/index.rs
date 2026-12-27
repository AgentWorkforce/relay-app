//! Reads a period's sessions from the local index (`history.db`'s catalog).

use super::{Digest, SCAN};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use std::collections::HashSet;
use std::path::Path;

fn failed() -> RpcError {
    RpcError::new(
        ErrorKind::Refused,
        "Agent Relay could not read the session index.",
    )
}

/// The sessions active from `since_ms` to `until_ms` in the index at
/// `path`, newest first, at most `SCAN`; reset-away sessions (the reset
/// baseline under `home`) and delegated children are left out.
pub fn read_index(
    path: &Path,
    home: &Path,
    since_ms: i64,
    until_ms: Option<i64>,
) -> Result<Vec<Digest>, RpcError> {
    let mut options = ai_hist::StoreOptions::default();
    options.db_path = Some(path.to_owned());
    options.read_only = true;
    let store = ai_hist::SessionStore::open(options).map_err(|_| failed())?;
    let baseline = home.join(".agentworkforce/session-reset-baseline.json");
    let ignored: HashSet<crate::history::delivery::SessionIdentity> = if baseline.exists() {
        serde_json::from_slice(&std::fs::read(baseline).map_err(|_| failed())?)
            .map_err(|_| failed())?
    } else {
        HashSet::new()
    };
    let mut query = ai_hist::CatalogQuery::default();
    query.scope = ai_hist::SessionScope::All;
    query.exclude_delegated = true;
    query.before_ms = until_ms.map(|until| until.saturating_add(1));
    query.page_size = 200;
    let mut digests = Vec::new();
    // The catalog is ordered by last activity, newest first: the period
    // ends at the first older row.
    for row in store.sessions(query).take(SCAN) {
        let row = row.map_err(|_| failed())?;
        if row.last_activity_ms.is_none_or(|last| last < since_ms) {
            break;
        }
        let identity = crate::history::delivery::SessionIdentity {
            source: row.source.as_str().into(),
            session_id: row.session_id.clone(),
        };
        if ignored.contains(&identity) {
            continue;
        }
        digests.push(digest_of(&row));
    }
    Ok(digests)
}

fn digest_of(row: &ai_hist::CatalogSession) -> Digest {
    let text = |value: &Option<String>| {
        value
            .as_deref()
            .map(agent_relay_node::relay::conductor::without_preamble)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let project = row
        .project_key
        .as_deref()
        .or(row.cwd.as_deref())
        .and_then(|key| key.trim_end_matches('/').rsplit('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    Digest {
        key: format!("{}:{}", row.source.as_str(), row.session_id),
        source: row.source.as_str().into(),
        title: crate::history::session_query::catalog_title(row),
        project,
        branch: row.git_branch.clone().filter(|b| !b.trim().is_empty()),
        first_ms: row.first_activity_ms,
        last_ms: row.last_activity_ms,
        asked: text(&row.first_prompt),
        outcome: text(&row.last_assistant_text),
        ..Digest::default()
    }
}
