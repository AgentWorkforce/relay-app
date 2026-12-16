//! Personal tags stay separate from the History feed. Never advertise an
//! incomplete snapshot as a replacement for event or agent tags.
use crate::contract::method;
use agent_relay_node::relay::{
    contract::answer,
    protocol::{ErrorKind, RpcError},
};
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SessionTagsParams {
    pub source: String,
    pub session_id: String,
    /// Omitted reads, an empty array clears personal tags.
    pub tags: Option<Vec<String>>,
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SessionTagsAnswer {
    pub tags: Vec<String>,
}

fn failed(_: rusqlite::Error) -> RpcError {
    RpcError::new(ErrorKind::StoreFailed, "Could not access local tags.")
}

fn edit(db: &Connection, p: SessionTagsParams) -> Result<SessionTagsAnswer, RpcError> {
    if p.source.trim().is_empty() || p.session_id.trim().is_empty() {
        return Err(RpcError::invalid_params("Select a session."));
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS personal_tags(
        source TEXT NOT NULL, session_id TEXT NOT NULL, tags TEXT NOT NULL,
        revision INTEGER NOT NULL DEFAULT 1, PRIMARY KEY(source,session_id))",
    )
    .map_err(failed)?;
    if let Some(input) = p.tags {
        let mut tags = Vec::new();
        for raw in input {
            let tag = raw.trim();
            if tag.is_empty() {
                continue;
            }
            if tag.chars().count() > 64 || tag.contains(',') || tag.chars().any(char::is_control) {
                return Err(RpcError::invalid_params("Use up to 64 characters per tag."));
            }
            if !tags.iter().any(|t| t == tag) {
                tags.push(tag.to_owned());
            }
            if tags.len() > 32 {
                return Err(RpcError::invalid_params("Use up to 32 tags."));
            }
        }
        db.execute(
            "INSERT INTO personal_tags(source,session_id,tags) VALUES(?1,?2,?3)
          ON CONFLICT(source,session_id) DO UPDATE SET tags=excluded.tags, revision=revision+1
          WHERE tags<>excluded.tags",
            params![p.source, p.session_id, tags.join(",")],
        )
        .map_err(failed)?;
        return Ok(SessionTagsAnswer { tags });
    }
    let raw: Option<String> = db
        .query_row(
            "SELECT tags FROM personal_tags WHERE source=?1 AND session_id=?2",
            params![p.source, p.session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(failed)?;
    Ok(SessionTagsAnswer {
        tags: raw
            .unwrap_or_default()
            .split_terminator(',')
            .map(str::to_owned)
            .collect(),
    })
}

pub async fn call(dir: &Path, raw: serde_json::Value) -> Result<serde_json::Value, RpcError> {
    let path = dir.join("personal-session-tags.sqlite");
    answer::<method::SessionTags, _>(raw, |params| async move {
        tokio::task::spawn_blocking(move || edit(&Connection::open(path).map_err(failed)?, params))
            .await
            .map_err(|_| RpcError::new(ErrorKind::StoreFailed, "Local tags unavailable."))?
    })
    .await
}

/// For the scoped History feed. None must omit the field even on a personal clear.
pub fn apply_snapshot(
    envelope: &mut serde_json::Map<String, serde_json::Value>,
    upstream: Option<Vec<String>>,
    personal: &[String],
) {
    if let Some(mut tags) = upstream {
        for tag in personal {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
        envelope.insert("tags".into(), serde_json::json!(tags));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_tags_are_scoped_and_clears_survive() {
        let db = Connection::open_in_memory().unwrap();
        let run = |source: &str, tags| {
            edit(
                &db,
                SessionTagsParams {
                    source: source.into(),
                    session_id: "same".into(),
                    tags,
                },
            )
            .unwrap()
            .tags
        };
        run("a", Some(vec![" one ".into(), "one".into()]));
        assert_eq!(run("a", None), ["one"]);
        assert!(run("b", None).is_empty());
        run("a", Some(vec![]));
        assert!(run("a", None).is_empty());
        assert_eq!(
            db.query_row("SELECT revision FROM personal_tags", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
    #[test]
    fn snapshot_requires_complete_feed() {
        let mut e = serde_json::Map::new();
        apply_snapshot(&mut e, None, &["local".into()]);
        assert!(!e.contains_key("tags"));
        apply_snapshot(
            &mut e,
            Some(vec!["event".into(), "agent".into()]),
            &["local".into()],
        );
        assert_eq!(e["tags"], serde_json::json!(["event", "agent", "local"]));
        apply_snapshot(&mut e, Some(vec![]), &[]);
        assert_eq!(e["tags"], serde_json::json!([]));
    }
}
