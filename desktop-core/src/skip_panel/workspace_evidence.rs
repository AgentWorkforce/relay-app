//! Bounded evidence from shared sessions visible in Your machines.

use super::evidence::{clip, in_period, Digest, OUTCOME_CHARS, TITLE_CHARS};
use crate::contract::{chat::HistoryPage, skip_panel::SkipEvidenceParams};
use agent_relay_node::relay::{
    conductor::without_preamble,
    daemon::Core,
    people::{RosterAgent, RosterQuery, RosterWhere},
};
use std::{collections::HashSet, sync::Arc, time::Duration};

const READ_BUDGET: Duration = Duration::from_secs(4);
const HISTORY_READS: usize = 12;

#[derive(Default)]
pub(super) struct WorkspaceEvidence {
    pub digests: Vec<Digest>,
    pub complete: bool,
}

pub(super) async fn read(core: &Arc<Core>, params: &SkipEvidenceParams) -> WorkspaceEvidence {
    let query = RosterQuery::default();
    let Ok(Ok(roster)) = tokio::time::timeout(READ_BUDGET, core.roster_list(&query)).await else {
        return WorkspaceEvidence::default();
    };
    let mut agents = roster.agents;
    let hidden: HashSet<_> = params.hidden.iter().map(String::as_str).collect();
    let only = params
        .keys
        .as_ref()
        .map(|keys| keys.iter().map(String::as_str).collect::<HashSet<_>>());
    // Presence can prioritize a history read, but does not establish work.
    agents.sort_by_key(|agent| std::cmp::Reverse(agent.last_seen_ms));
    let mut seen = HashSet::new();
    let mut candidates = agents.iter().filter_map(|agent| {
        let id = agent.session_id.as_deref().filter(|id| !id.is_empty())?;
        let source = agent
            .provider
            .as_deref()
            .filter(|source| !source.is_empty())?;
        let key = format!("{source}:{id}");
        if agent.kind != "agent"
            || agent.where_runs == RosterWhere::ThisComputer
            || hidden.contains(key.as_str())
            || only
                .as_ref()
                .is_some_and(|keys| !keys.contains(key.as_str()))
            || !seen.insert(key.clone())
        {
            return None;
        }
        Some((agent, id, source, key))
    });
    let mut result = WorkspaceEvidence {
        complete: roster.unread_statuses.is_empty(),
        ..Default::default()
    };
    let reads: Vec<_> = candidates.by_ref().take(HISTORY_READS).collect();
    if candidates.next().is_some() {
        result.complete = false;
    }
    for (digest, read) in futures_util::future::join_all(reads.into_iter().map(
        |(agent, id, source, key)| async move {
            let history = tokio::time::timeout(
                READ_BUDGET,
                crate::cloud_chat::shared_session_history(core, id, Some(source)),
            )
            .await
            .ok()
            .and_then(Result::ok);
            let complete = history.as_ref().is_some_and(|page| {
                page.next_cursor.is_none()
                    || page
                        .events
                        .iter()
                        .any(|event| event_time(event).is_some_and(|ms| ms < params.since_ms))
            });
            let digest = digest(agent, source, key, history.as_ref(), params);
            (digest, complete)
        },
    ))
    .await
    {
        result.digests.extend(digest);
        result.complete &= read;
    }
    result
}

fn event_time(event: &crate::contract::chat::SessionEvent) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(event.ts.as_deref()?)
        .ok()
        .map(|ts| ts.timestamp_millis())
}

fn digest(
    agent: &RosterAgent,
    source: &str,
    key: String,
    history: Option<&HistoryPage>,
    params: &SkipEvidenceParams,
) -> Option<Digest> {
    let activity = agent.activity.as_ref();
    let activity_ms = activity
        .and_then(|activity| activity.updated_ms)
        .filter(|&ms| in_period(params, ms));
    let mut last_ms = activity_ms;
    let mut outcome: Option<(i64, String)> = None;
    for event in history.into_iter().flat_map(|page| &page.events) {
        let Some(ms) = event_time(event).filter(|&ms| in_period(params, ms)) else {
            continue;
        };
        last_ms = last_ms.max(Some(ms));
        if event.kind.as_deref() == Some("message")
            && event.tool_name.is_none()
            && matches!(event.actor_role.as_deref(), Some("assistant" | "agent"))
            && outcome.as_ref().is_none_or(|(newest, _)| ms > *newest)
        {
            if let Some(text) = event
                .content
                .as_deref()
                .map(without_preamble)
                .filter(|text| !text.trim().is_empty())
            {
                outcome = Some((ms, clip(text, OUTCOME_CHARS)));
            }
        }
    }
    Some(Digest {
        key,
        source: clip(source, TITLE_CHARS),
        title: agent.name.clone(),
        project: activity.and_then(|activity| activity.repo.clone()),
        branch: activity.and_then(|activity| activity.branch.clone()),
        last_ms: Some(last_ms?),
        outcome: outcome.map(|(_, text)| text),
        running: agent.liveness.is_running(),
        machine: Some(clip(
            agent.host.as_deref().unwrap_or("workspace"),
            TITLE_CHARS,
        )),
        activity: activity
            .filter(|_| activity_ms.is_some())
            .and_then(|activity| activity.doing.as_deref())
            .map(|text| clip(text, OUTCOME_CHARS)),
        ..Digest::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skip_panel::evidence::{evidence_with_coverage, merge, Coverage};
    use agent_relay_node::relay::people::Liveness;
    use serde_json::json;

    #[test]
    fn shared_outcomes_survive_an_unavailable_local_index() {
        let since = chrono::DateTime::parse_from_rfc3339("2026-12-25T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        let params = SkipEvidenceParams {
            since_ms: since,
            until_ms: None,
            period: "Today".into(),
            keys: None,
            hidden: vec![],
            handles: vec![],
            tasks: vec![],
            titles: vec![],
        };
        let agent = RosterAgent {
            name: "reviewer".into(),
            address: None,
            kind: "agent".into(),
            where_runs: RosterWhere::OtherDesktop,
            status: "active".into(),
            liveness: Liveness::Live,
            last_seen_ms: Some(since + 2000),
            description: String::new(),
            host: Some("Build Mac".into()),
            owner_hash: None,
            session_id: Some("remote".into()),
            is_self: true,
            provider: Some("codex".into()),
            activity: None,
        };
        assert!(
            digest(&agent, "codex", "codex:remote".into(), None, &params).is_none(),
            "a heartbeat alone is not evidence of session work"
        );
        let history = serde_json::from_value(json!({"events":[
            {"id":"1","event_id":"1","ts":"2026-12-25T01:00:00Z","kind":"message","actor_role":"assistant","content":"Merged the fix."},
            {"id":"2","event_id":"2","ts":"2026-12-25T02:00:00Z","kind":"tool","actor_role":"assistant","content":"Unrelated tool output."},
            {"id":"3","event_id":"3","ts":"2026-12-24T23:00:00Z","kind":"message","actor_role":"assistant","content":"Yesterday."}
        ]})).unwrap();
        let remote = digest(
            &agent,
            "codex",
            "codex:remote".into(),
            Some(&history),
            &params,
        )
        .unwrap();
        let (digests, running) = merge(&params, vec![], vec![], vec![remote.clone()]);
        let coverage = Coverage {
            index: false,
            workspace: true,
        };
        let evidence = evidence_with_coverage(
            &params,
            digests,
            &running,
            std::time::Instant::now(),
            coverage,
        );
        assert!(evidence.text.contains("shared from Build Mac"));
        assert!(evidence.text.contains("Outcome: Merged the fix."));
        assert!(evidence
            .fallback
            .contains("The local session index was unavailable."));
        assert!(evidence.fallback.contains("Merged the fix."));
        assert!(!evidence.text.contains("Unrelated tool output."));
        assert_eq!(evidence.references[0].key, "codex:remote");

        let local = Digest {
            key: remote.key.clone(),
            source: remote.source.clone(),
            last_ms: Some(since + 86_000_000),
            ..Digest::default()
        };
        let (merged, _) = merge(&params, vec![local], vec![], vec![remote.clone()]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].outcome.as_deref(), Some("Merged the fix."));

        let narrowed = SkipEvidenceParams {
            keys: Some(vec![]),
            ..params
        };
        let empty = evidence_with_coverage(
            &narrowed,
            vec![remote],
            &running,
            std::time::Instant::now(),
            coverage,
        );
        assert!(empty.references.is_empty());
        assert!(empty.fallback.contains("No selected sessions"));
    }
}
