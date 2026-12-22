//! What Home asks the core's session index for before a question
//! (`skip_panel.evidence`), and Skip's `[S3]` citations as links. The Mac
//! asks and links the same (`SkipEvidence.swift`).

use crate::models::{OrchestratorScope, WorkGroupState, WorkGroupTopic};
use agent_relay_desktop_core::contract::skip_panel::{
    SkipEvidenceParams, SkipEvidenceReference, SkipEvidenceTask,
};
use chrono::{DateTime, Datelike, Duration, Local, TimeZone};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const SKIP_EVIDENCE_PERIODS: [&str; 3] = ["Today", "This week", "This month"];
/// A local answer that has written nothing by then gives way to the session
/// index's own list.
pub const SKIP_FALLBACK_AFTER: std::time::Duration = std::time::Duration::from_secs(45);
pub const SKIP_CITATION_SCHEME: &str = "agentrelay-skip";

/// The chosen Time scope's period, else today, and its start in local time.
pub fn skip_evidence_period(scopes: &[OrchestratorScope], now: DateTime<Local>) -> (String, i64) {
    let label = scopes
        .iter()
        .rev()
        .find(|s| s.kind == "Time" && SKIP_EVIDENCE_PERIODS.contains(&s.title.as_str()))
        .map_or("Today", |s| s.title.as_str())
        .to_string();
    let today = now.date_naive();
    let start = match label.as_str() {
        "This week" => today - Duration::days(i64::from(today.weekday().num_days_from_monday())),
        "This month" => today.with_day(1).unwrap_or(today),
        _ => today,
    };
    let since = start
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| Local.from_local_datetime(&midnight).earliest())
        .map_or_else(|| now.timestamp_millis(), |at| at.timestamp_millis());
    (label, since)
}

fn members(topic: &WorkGroupTopic) -> Vec<String> {
    topic
        .outline()
        .iter()
        .map(|(_, node)| format!("{}:{}", node.session.source, node.session.session_id))
        .collect()
}

/// The sessions a chosen Session, Person, Agent or Task scope names; none
/// when no scope narrows the question.
pub fn skip_evidence_keys(
    scopes: &[OrchestratorScope],
    captured: &HashMap<String, BTreeSet<String>>,
    topics: &[WorkGroupTopic],
) -> Option<Vec<String>> {
    let mut keys = BTreeSet::new();
    let mut narrowed = false;
    for scope in scopes {
        if skip_scope_names_sessions(scope) {
            if let Some(ids) = captured.get(&scope.reference) {
                narrowed = true;
                keys.extend(ids.iter().cloned());
            }
        } else if let Some(id) = scope
            .reference
            .strip_prefix("work-group:")
            .filter(|_| scope.kind == "Task")
        {
            narrowed = true;
            if let Some(topic) = topics.iter().find(|t| t.id == id) {
                keys.extend(members(topic));
            }
        }
    }
    narrowed.then(|| keys.into_iter().collect())
}

/// Scopes whose chosen sessions are the question's evidence: a session, or
/// the sessions of one person's or one agent's agents.
pub fn skip_scope_names_sessions(scope: &OrchestratorScope) -> bool {
    matches!(scope.kind.as_str(), "Session" | "Person" | "Agent")
}

pub fn skip_evidence_task(topic: &WorkGroupTopic) -> SkipEvidenceTask {
    let mut state = Vec::new();
    match topic.state {
        WorkGroupState::Completed => state.push("completed".to_string()),
        WorkGroupState::Open => state.push("open".to_string()),
        WorkGroupState::Unknown => {}
    }
    if topic.open_requests > 0 {
        state.push(crate::models::work_group_open_requests(topic.open_requests));
    }
    let mut summary = topic.generated_summary.clone();
    if !topic.pull_requests.is_empty() {
        if !summary.is_empty() {
            summary.push(' ');
        }
        let prs: Vec<String> = topic
            .pull_requests
            .iter()
            .take(6)
            .map(|pr| pr.text())
            .collect();
        summary.push_str(&format!("PRs: {}.", prs.join(", ")));
    }
    SkipEvidenceTask {
        title: topic.label.clone(),
        summary,
        state: (!state.is_empty()).then(|| state.join(", ")),
        keys: members(topic),
    }
}

/// The request for Home's evidence. `titles` are the sessions the app
/// lists, by key, with their shown titles.
pub fn skip_evidence_params(
    scopes: &[OrchestratorScope],
    captured: &HashMap<String, BTreeSet<String>>,
    hidden: &HashSet<String>,
    titles: &[(String, String)],
    topics: &[WorkGroupTopic],
    references: &BTreeMap<String, SkipEvidenceReference>,
    now: DateTime<Local>,
) -> SkipEvidenceParams {
    let (period, since_ms) = skip_evidence_period(scopes, now);
    let mut hidden: Vec<String> = hidden.iter().cloned().collect();
    hidden.sort();
    SkipEvidenceParams {
        since_ms,
        until_ms: None,
        period,
        keys: skip_evidence_keys(scopes, captured, topics),
        handles: references.values().cloned().collect(),
        tasks: topics
            .iter()
            .filter(|t| {
                t.expires_at
                    .is_none_or(|at| now.with_timezone(&chrono::Utc) < at)
            })
            .take(12)
            .map(skip_evidence_task)
            .collect(),
        titles: titles
            .iter()
            .filter(|(key, _)| !hidden.contains(key))
            .map(|(key, title)| SkipEvidenceReference {
                handle: String::new(),
                key: key.clone(),
                title: title.clone(),
            })
            .collect(),
        hidden,
    }
}

/// The answer shown when the local assistant cannot answer: why, then the
/// session index's own list.
pub fn skip_fallback_answer(reason: &str, fallback: &str) -> String {
    format!("{reason}, so here is what the session index shows.\n\n{fallback}")
}

/// `text` with each known handle, alone or in a list such as `[S1, S4]`,
/// turned into a Markdown link labelled with the session's title. Unknown
/// handles stay as written; code spans are left alone.
pub fn skip_citations_linked(
    text: &str,
    references: &BTreeMap<String, SkipEvidenceReference>,
) -> String {
    if references.is_empty() {
        return text.to_string();
    }
    let mut result = String::new();
    for (index, part) in text.split('`').enumerate() {
        if index > 0 {
            result.push('`');
        }
        if index % 2 == 1 {
            result.push_str(part);
            continue;
        }
        let mut rest = part;
        while let Some(open) = rest.find('[') {
            result.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let linked = after.find(']').and_then(|close| {
                let inner = &after[..close];
                let tail = &after[close + 1..];
                if tail.starts_with('(') {
                    return None;
                }
                let handles: Vec<&str> = inner.split(',').map(str::trim).collect();
                let valid = handles.iter().all(|h| {
                    h.len() > 1 && h.starts_with('S') && h[1..].chars().all(|c| c.is_ascii_digit())
                });
                valid.then(|| {
                    let links: Vec<String> = handles
                        .iter()
                        .map(|handle| match references.get(*handle) {
                            Some(r) => {
                                format!("[{}]({})", label(&r.title), skip_citation_uri(&r.key))
                            }
                            None => format!("[{handle}]"),
                        })
                        .collect();
                    (links.join(", "), close)
                })
            });
            match linked {
                Some((links, close)) => {
                    result.push_str(&links);
                    rest = &after[close + 1..];
                }
                None => {
                    result.push('[');
                    rest = after;
                }
            }
        }
        result.push_str(rest);
    }
    result
}

pub fn skip_citation_uri(key: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("key", key)
        .finish();
    format!("{SKIP_CITATION_SCHEME}://session?{query}")
}

/// The session key a citation link names.
pub fn skip_citation_key(uri: &str) -> Option<String> {
    let uri = url::Url::parse(uri).ok()?;
    if uri.scheme() != SKIP_CITATION_SCHEME || uri.host_str() != Some("session") {
        return None;
    }
    uri.query_pairs()
        .find(|(name, _)| name == "key")
        .map(|(_, value)| value.into_owned())
}

fn label(title: &str) -> String {
    let flat = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('[', "(")
        .replace(']', ")");
    let short = if flat.chars().count() <= 48 {
        flat
    } else {
        format!("{}…", flat.chars().take(47).collect::<String>())
    };
    if short.is_empty() {
        "session".into()
    } else {
        short
    }
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
