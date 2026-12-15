use super::*;
use serde_json::json;

fn row(id: &str) -> LocalSessionRow {
    serde_json::from_value(json!({"upload":{"source":"codex", "session_id":id, "title":id,"is_agent":false,"included":false,"status":"not_shared","first_activity_ms":946684800000i64,"last_activity_ms":946685400000i64},"relay":null})).unwrap()
}

fn agent(kind: &str, owner: Option<&str>, session: Option<&str>) -> RosterAgent {
    serde_json::from_value(json!({"name":"same-name","address":null,"kind":kind,"where":"this_computer","status":"active","liveness":"live","description":"A description is not association proof", "owner_hash":owner,"provider":"codex","session_id":session,"is_self":false})).unwrap()
}

#[test]
fn time_evidence_has_absolute_timestamps_and_a_bounded_visible_snapshot() {
    let rows: Vec<_> = (0..61).map(|i| row(&format!("visible-{i:02}"))).collect();
    let text = orchestrator_metadata(
        &rows,
        Some("This week"),
        "2000-01-01T01:00:00Z".parse().unwrap(),
    );
    assert!(text.contains("Requested time filter: This week"));
    assert!(text.contains("updated_at=2000-01-01T00:10:00"));
    assert!(text.contains("visible-00") && !text.contains("visible-60"));
    assert!(text.len() <= 10_000);
}

#[test]
fn roster_context_requires_owner_or_qualified_session_proof() {
    let visible = vec![row("one"), row("two")];
    let verified = agent("agent", Some("owner"), Some("one"));
    let unknown = agent("agent", Some("owner"), None);
    assert_eq!(
        orchestrator_roster_rows(&verified, &[], &visible)
            .iter()
            .map(LocalSessionRow::key)
            .collect::<Vec<_>>(),
        ["codex:one"]
    );
    assert!(orchestrator_roster_rows(&unknown, &[], &visible).is_empty());
    let human = agent("human", Some("owner"), None);
    assert_eq!(
        orchestrator_roster_rows(&human, &[verified], &visible).len(),
        1
    );
    assert!(orchestrator_roster_rows(&agent("human", None, None), &[], &visible).is_empty());
    assert!(orchestrator_metadata(&[], None, Utc::now())
        .contains("No matching visible session evidence"));
}

#[test]
fn task_context_preserves_qualified_summary_and_loses_expired_or_revoked_labels() {
    let now = "2000-01-01T00:15:00Z".parse::<DateTime<Utc>>().unwrap();
    let page = serde_json::from_str(include_str!(
        "../../../../shared/work-groups/v2-a-exact-labelled.json"
    ))
    .unwrap();
    let groups = crate::models::work_groups_traversal(&[page], "example-workspace").unwrap();
    let topic = WorkGroupTopic::at(&groups[0], now);
    let (_, text) = orchestrator_task_evidence(&topic, &[], now).unwrap();
    assert!(!text.contains("Moving the pipeline buckets"));
    assert!(!text.contains("Approved"));
    let later = "2000-01-03T00:00:00Z".parse().unwrap();
    let (scope, text) = orchestrator_task_evidence(&topic, &[], later).unwrap();
    assert!(!scope.title.contains("Bucket and worker"));
    assert!(!text.contains("Moving the pipeline buckets"));
    let revoked = serde_json::from_str(include_str!(
        "../../../../shared/work-groups/v2-c-revoked-member.json"
    ))
    .unwrap();
    let groups = crate::models::work_groups_traversal(&[revoked], "example-workspace").unwrap();
    let (_, text) =
        orchestrator_task_evidence(&WorkGroupTopic::at(&groups[0], now), &[], now).unwrap();
    assert!(!text.contains("Moving the pipeline buckets"));
}

#[test]
fn time_context_omits_sessions_outside_the_period_and_unknown_timestamps() {
    let old = row("outside-period");
    let mut recent = row("inside-period");
    recent.upload.as_mut().unwrap().first_activity_ms = Some(978393599000);
    recent.upload.as_mut().unwrap().last_activity_ms = Some(978393599000);
    let mut unknown = row("unknown-time");
    unknown.upload.as_mut().unwrap().first_activity_ms = None;
    unknown.upload.as_mut().unwrap().last_activity_ms = None;
    let text = orchestrator_metadata(
        &[old, recent, unknown],
        Some("Today"),
        "2001-01-01T23:59:59Z".parse().unwrap(),
    );
    assert!(text.contains("inside-period"));
    assert!(!text.contains("outside-period"));
    assert!(!text.contains("unknown-time"));
}

#[test]
fn open_agent_requires_explicit_command_and_exact_name() {
    let target = session_open_target("Open the agent license-busl-rollout-4").unwrap();
    assert_eq!(session_open_target("how do I open @foo"), None);
    assert_eq!(session_open_target("open agent foo and reply"), None);
    let mut rows = [row("one"), row("two")];
    for item in &mut rows {
        item.upload.as_mut().unwrap().title =
            "You are license-busl-rollout-4, spawned by emgrok".into();
    }
    assert_eq!(matching_sessions(&target, &rows, &[]).len(), 2);
    assert_eq!(
        matching_sessions(&target, &rows[..1], &[])[0].session_id(),
        "one"
    );
    assert!(matching_sessions("license", &rows, &[]).is_empty());
}
