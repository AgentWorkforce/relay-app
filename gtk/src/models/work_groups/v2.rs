//! Display metadata from pipeline contract /2, revision 839cd327. Labels
//! cannot determine membership, ids or access.
use super::*;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

type Checked = Result<(), WorkGroupsInvalid>;
fn require(valid: bool) -> Checked {
    if valid {
        Ok(())
    } else {
        Err(WorkGroupsInvalid::Metadata)
    }
}
fn has(value: &Value, key: &str) -> bool {
    value.as_object().is_some_and(|v| v.contains_key(key))
}
fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn empty(value: &Value) -> bool {
    value.as_array().is_some_and(Vec::is_empty)
}
fn date(value: &Value) -> Option<DateTime<Utc>> {
    value.as_str().and_then(parse_time)
}
fn text(value: &Value, max: usize) -> bool {
    value
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= max)
}
fn hash(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.starts_with("sha256:")
            && s.len() == 71
            && s[7..]
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}
fn norm(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn validate(group: &Value) -> Checked {
    require(
        [
            "title",
            "titleSource",
            "generatedSummary",
            "generation",
            "labelFallback",
        ]
        .iter()
        .all(|key| !has(group, key) || !group[*key].is_null()),
    )?;
    let title = group["title"].as_str();
    let source = group["titleSource"].as_str();
    require(title.is_none() == source.is_none())?;
    if has(group, "title") {
        require(
            text(&group["title"], 80)
                && matches!(source, Some("model" | "task_title" | "spawn_root")),
        )?;
    }
    let summary = group["generatedSummary"]["text"].as_str();
    if has(group, "generatedSummary") {
        require(text(&group["generatedSummary"]["text"], 600))?;
    }
    let model = source == Some("model") || has(group, "generatedSummary");
    require(model == has(group, "generation") && !(model && has(group, "labelFallback")))?;
    if let (Some(title), Some(summary)) = (title, summary) {
        require(!norm(summary).starts_with(&norm(title)))?;
    }
    if has(group, "labelFallback") {
        require(matches!(
            group["labelFallback"].as_str(),
            Some(
                "labels_off"
                    | "pending"
                    | "model_failed"
                    | "unsafe_output"
                    | "budget"
                    | "expired"
                    | "inputs_unavailable"
            )
        ))?;
    }
    if model {
        generation(&group["generation"], group["memberCount"].as_u64())?;
    }
    match group["kind"].as_str() {
        Some("explicit") => exact(group),
        Some("semantic") => semantic(group),
        _ => Err(WorkGroupsInvalid::Metadata),
    }
}
fn generation(value: &Value, members: Option<u64>) -> Checked {
    require(
        ["model", "promptVersion", "schemaVersion"]
            .iter()
            .all(|key| text(&value[*key], usize::MAX)),
    )?;
    require(
        hash(&value["inputsFingerprint"])
            && value["inputMemberCount"].as_u64() == members
            && members.is_some_and(|n| n > 0),
    )?;
    require(matches!(value["state"].as_str(), Some("fresh" | "stale")))?;
    times(value)
}
fn exact(group: &Value) -> Checked {
    for member in items(&group["members"]) {
        if !has(member, "membershipOrigin") {
            continue;
        }
        let kind = match member["membershipOrigin"].as_str() {
            Some("spawn") => "spawn",
            Some("task_title") => "declaration",
            _ => return Err(WorkGroupsInvalid::Metadata),
        };
        require(
            items(&member["membershipEvidence"])
                .iter()
                .any(|v| v["kind"] == kind),
        )?;
    }
    Ok(())
}
fn semantic(group: &Value) -> Checked {
    semantic_identity(group)?;
    let members = items(&group["members"]);
    require(
        (2..=12).contains(&members.len())
            && group["memberCount"].as_u64() == Some(members.len() as u64),
    )?;
    score(&group["confidence"])?;
    times(&group["freshness"])?;
    require(date(&group["freshness"]["through"]).is_some())?;
    require(
        ["ownerSessions", "edges", "decisions", "pullRequests"]
            .iter()
            .all(|key| empty(&group[*key])),
    )?;
    require(
        group["outcome"]["state"] == "unknown"
            && group["outcome"]["reason"].is_null()
            && empty(&group["outcome"]["evidence"]),
    )?;
    for member in members {
        semantic_member(member)?;
    }
    let evidence = items(&group["evidence"]);
    require(!evidence.is_empty())?;
    for value in evidence {
        recorded(value)?;
        require(
            members
                .iter()
                .any(|member| member["session"] == value["session"]),
        )?;
    }
    Ok(())
}
fn semantic_identity(group: &Value) -> Checked {
    let suffix = group["id"]
        .as_str()
        .and_then(|s| s.strip_prefix("wg_semantic_"));
    require(suffix.is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 200
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    }))?;
    require(
        !has(group, "summary") && (!has(group, "titleSource") || group["titleSource"] == "model"),
    )?;
    Ok(())
}
fn semantic_member(member: &Value) -> Checked {
    require(member["membershipOrigin"] == "semantic" && member["role"] == "unknown")?;
    score(&member["confidence"])?;
    let evidence = items(&member["membershipEvidence"]);
    require(!evidence.is_empty())?;
    for value in evidence {
        recorded(value)?;
        require(value["session"] == member["session"])?;
    }
    Ok(())
}
fn recorded(value: &Value) -> Checked {
    require(value["kind"] == "recorded_summary" && date(&value["summaryVersion"]).is_some())?;
    require(hash(&value["summarySha256"]) && hash(&value["candidateFingerprint"]))?;
    require(
        text(&value["session"]["source"], usize::MAX)
            && text(&value["session"]["sessionId"], usize::MAX),
    )
}
fn score(value: &Value) -> Checked {
    require(
        value["score"]
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
            && text(&value["version"], usize::MAX),
    )
}
fn times(value: &Value) -> Checked {
    require(
        date(&value["generatedAt"])
            .zip(date(&value["expiresAt"]))
            .is_some_and(|(a, b)| a < b),
    )
}
pub(super) fn expiry(group: &Value) -> Option<DateTime<Utc>> {
    date(&group["freshness"]["expiresAt"])
}
pub(super) fn label_expiry(group: &Value) -> Option<DateTime<Utc>> {
    date(&group["generation"]["expiresAt"])
}
pub(super) fn display(group: &Value, now: DateTime<Utc>) -> (Option<String>, Option<String>) {
    let generation = &group["generation"];
    let fresh = generation["state"] == "fresh"
        && date(&generation["generatedAt"]).is_some_and(|at| at <= now)
        && date(&generation["expiresAt"]).is_some_and(|at| now < at);
    let title = if group["titleSource"] == "model" && !fresh {
        None
    } else {
        group["title"].as_str().map(str::to_owned)
    };
    (
        title,
        fresh
            .then(|| {
                group["generatedSummary"]["text"]
                    .as_str()
                    .map(str::to_owned)
            })
            .flatten(),
    )
}
