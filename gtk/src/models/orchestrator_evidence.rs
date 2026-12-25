//! Read-only evidence from a bounded page; references never grant access.
use super::{LocalSessionRow, OrchestratorScope, WorkGroupTopic};
use agent_relay_node::relay::people::RosterAgent;
use chrono::{DateTime, Datelike, Local, TimeZone, Utc};

#[cfg(test)]
mod tests;

pub fn orchestrator_metadata(
    rows: &[LocalSessionRow],
    period: Option<&str>,
    now: DateTime<Utc>,
) -> String {
    let mut lines = vec![format!(
        "Visible session metadata snapshot: {}",
        now.to_rfc3339()
    )];
    let mut start_bound = None;
    if let Some(period) = period {
        lines.push(format!("Requested time filter: {period}. Use only the timestamps below; unknown timestamps are not evidence of activity in that period."));
        let local = now.with_timezone(&Local);
        let today = local.date_naive();
        let first = match period {
            "This week" => {
                today - chrono::Duration::days(local.weekday().num_days_from_monday().into())
            }
            "This month" => today.with_day(1).unwrap_or(today),
            _ => today,
        };
        if let Some(start) = first
            .and_hms_opt(0, 0, 0)
            .and_then(|date| Local.from_local_datetime(&date).earliest())
        {
            start_bound = Some(start.with_timezone(&Utc));
            lines.push(format!(
                "Local period starts at {}; snapshot ends at {}.",
                start.to_rfc3339(),
                local.to_rfc3339()
            ));
        }
    }
    let selected: Vec<_> = rows
        .iter()
        .filter(|row| {
            period.is_none()
                || start_bound.is_some_and(|start| {
                    [row.updated(), row.created_at()]
                        .into_iter()
                        .flatten()
                        .filter_map(DateTime::<Utc>::from_timestamp_millis)
                        .any(|at| start <= at && at <= now)
                })
        })
        .take(60)
        .collect();
    if selected.is_empty() {
        lines.push("No matching visible session evidence. Reference only; no additional sessions were read.".into());
    }
    for row in selected {
        let timestamp = |ms: Option<i64>| {
            ms.and_then(DateTime::from_timestamp_millis)
                .map(|at| at.to_rfc3339())
                .unwrap_or_else(|| "unknown".into())
        };
        lines.push(format!(
            "- {} [{}:{}]; updated_at={}; created_at={}",
            row.title().chars().take(160).collect::<String>(),
            row.source(),
            row.session_id(),
            timestamp(row.updated()),
            timestamp(row.created_at())
        ));
    }
    lines.join("\n").chars().take(10_000).collect()
}

pub fn orchestrator_roster_agents<'a>(subject: &'a RosterAgent, roster: &'a [RosterAgent]) -> Vec<&'a RosterAgent> {
    if subject.kind == "human" {
        roster
            .iter()
            .filter(|agent| {
                agent.kind == "agent"
                    && subject.owner_hash.as_ref().is_some_and(|owner| {
                        !owner.is_empty() && agent.owner_hash.as_ref() == Some(owner)
                    })
            })
            .collect()
    } else {
        vec![subject]
    }
}

pub fn orchestrator_roster_rows(
    subject: &RosterAgent,
    roster: &[RosterAgent],
    visible: &[LocalSessionRow],
) -> Vec<LocalSessionRow> {
    let agents = orchestrator_roster_agents(subject, roster);
    visible
        .iter()
        .filter(|row| {
            agents.iter().any(|agent| {
                agent.address.as_ref().is_some_and(|address| {
                    !address.is_empty()
                        && row
                            .relay
                            .as_ref()
                            .and_then(|relay| relay.registration.as_ref())
                            .is_some_and(|registration| registration.address == *address)
                }) || (agent.provider.as_deref() == Some(row.source())
                    && agent.session_id.as_deref() == Some(row.session_id().as_str()))
            })
        })
        .take(60)
        .cloned()
        .collect()
}

pub fn orchestrator_task_evidence(
    group: &WorkGroupTopic,
    visible: &[LocalSessionRow],
    now: DateTime<Utc>,
) -> Option<(OrchestratorScope, String)> {
    if group.expires_at.is_some_and(|expiry| now >= expiry) {
        return None;
    }
    let group = group.refreshed(now);
    let rows: Vec<_> = visible
        .iter()
        .filter(|row| {
            group.outline().iter().any(|(_, node)| {
                node.session.source == row.source() && node.session.session_id == row.session_id()
            })
        })
        .take(60)
        .cloned()
        .collect();
    let detail = format!(
        "Task summary: {}\n{}",
        if group.generated_summary.is_empty() {
            "No current generated summary is available."
        } else {
            &group.generated_summary
        },
        orchestrator_metadata(&rows, None, now)
    );
    Some((
        OrchestratorScope {
            kind: "Task".into(),
            title: group.label,
            reference: format!("work-group:{}", group.id),
        },
        detail.chars().take(10_000).collect(),
    ))
}

/// Native navigation only. Never interpret a provider response as a command.
pub fn session_open_target(text: &str) -> Option<String> {
    let text = text.to_lowercase();
    let words = text.split_whitespace().collect::<Vec<_>>();
    let last = match words.as_slice() {
        ["open", "agent" | "session", name] | ["open", "the", "agent" | "session", name] => name,
        ["open", name] if name.starts_with('@') => name,
        _ => return None,
    };
    let name = last.strip_prefix('@').unwrap_or(last);
    (!name.is_empty()).then(|| name.to_string())
}

pub fn matching_sessions(
    target: &str,
    visible: &[LocalSessionRow],
    roster: &[RosterAgent],
) -> Vec<LocalSessionRow> {
    let ids: Vec<_> = visible
        .iter()
        .filter(|row| {
            row.key().to_lowercase() == target || row.session_id().to_lowercase() == target
        })
        .cloned()
        .collect();
    if !ids.is_empty() {
        return ids;
    }
    let linked: std::collections::HashSet<_> = roster
        .iter()
        .filter(|a| {
            a.kind == "agent"
                && (a.name.to_lowercase() == target
                    || a.address
                        .as_ref()
                        .is_some_and(|v| v.to_lowercase() == target))
        })
        .flat_map(|a| orchestrator_roster_rows(a, roster, visible))
        .map(|r| r.key())
        .collect();
    let prefix = format!("you are {target}, spawned by ");
    visible
        .iter()
        .filter(|row| {
            let title = row.title().to_lowercase();
            linked.contains(&row.key())
                || title == target
                || title.starts_with(&prefix)
                || row
                    .relay
                    .as_ref()
                    .and_then(|r| r.registration.as_ref())
                    .is_some_and(|r| {
                        r.name.to_lowercase() == target
                            || r.address.to_lowercase() == target
                            || r.alias.as_ref().is_some_and(|s| s.to_lowercase() == target)
                    })
        })
        .cloned()
        .collect()
}
