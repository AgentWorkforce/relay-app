use super::*;
use agent_relay_desktop_core::contract::task_tree::TaskTreeManager;
use serde_json::Value;

/// The shared goldens, merged as `tasks.tree` merges them (the raw pages'
/// `agentRef` is left out; the core lifts it to `owner_address`).
fn tree() -> TaskTreeAnswer {
    let pages: Vec<Value> = [
        include_str!("../../../../shared/task-tree/page-one.json"),
        include_str!("../../../../shared/task-tree/page-two.json"),
    ]
    .iter()
    .map(|text| serde_json::from_str(text).unwrap())
    .collect();
    let mut tree = TaskTreeAnswer {
        outcome: TaskTreeOutcome::Ok,
        visibility: Some("checked".into()),
        ..TaskTreeAnswer::default()
    };
    for page in pages {
        let managers: Vec<TaskTreeManager> =
            serde_json::from_value(page["managers"].clone()).unwrap();
        tree.managers.extend(managers);
        let unmanaged: Vec<TaskTreeNode> =
            serde_json::from_value(page["unmanaged"].clone()).unwrap();
        tree.unmanaged.extend(unmanaged);
        let settled: Vec<TaskTreeNode> = serde_json::from_value(page["settled"].clone()).unwrap();
        tree.settled.extend(settled);
    }
    tree
}

/// 2026-12-20T18:00:00Z, the goldens' `as_of`.
const NOW: i64 = 1_797_789_600_000;

fn titles(group: &TaskTreeGroup) -> Vec<(usize, String, Option<String>)> {
    group
        .rows
        .iter()
        .map(|row| (row.depth, row.title.clone(), row.detail.clone()))
        .collect()
}

#[test]
fn now_is_the_goldens_as_of() {
    assert_eq!(
        DateTime::parse_from_rfc3339("2026-12-20T18:00:00.000Z")
            .unwrap()
            .timestamp_millis(),
        NOW
    );
}

#[test]
fn by_agent_lists_each_orchestrator_then_no_orchestrator_then_done() {
    let groups = groups(&tree(), TaskTreeGrouping::ByAgent, NOW);
    let headings: Vec<_> = groups.iter().map(|g| g.heading.title.as_str()).collect();
    assert_eq!(headings, ["relay-madre", "kjgrok", NO_ORCHESTRATOR, DONE]);
    let madre = &groups[0];
    assert_eq!(
        madre.heading.kind,
        TaskTreeRowKind::Manager { online: Some(true) }
    );
    // The newest change is Guidance no-hold sync's, at 17:59.
    assert_eq!(madre.heading.trailing.as_deref(), Some("1m"));
    assert!(!madre.collapsed_by_default);
    assert_eq!(
        titles(madre),
        vec![
            (
                1,
                "Guidance no-hold sync".into(),
                Some("guidance-sync".into())
            ),
            (1, "Remove repo docs".into(), Some("docs-remover".into())),
            (
                2,
                "Review the docs removal".into(),
                Some("docs-reviewer".into())
            ),
            (1, "Issue audit".into(), Some(UNASSIGNED.into())),
        ]
    );
    assert_eq!(
        groups[1].heading.kind,
        TaskTreeRowKind::Manager {
            online: Some(false)
        }
    );
    assert!(groups[3].collapsed_by_default);
    assert_eq!(groups[3].heading.kind, TaskTreeRowKind::Section);
}

#[test]
fn by_task_heads_each_active_root_with_its_owner_then_its_sub_agents() {
    let groups = groups(&tree(), TaskTreeGrouping::ByTask, NOW);
    let headings: Vec<_> = groups.iter().map(|g| g.heading.title.as_str()).collect();
    assert_eq!(
        headings,
        [
            "Guidance no-hold sync",
            "Remove repo docs",
            "Issue audit",
            "PR triage",
            "PR reviewer",
            DONE
        ]
    );
    let docs = &groups[1];
    assert_eq!(
        docs.heading.detail.as_deref(),
        Some("Orchestrator: relay-madre")
    );
    assert_eq!(
        titles(docs),
        vec![
            (1, "docs-remover".into(), None),
            (
                1,
                "docs-reviewer".into(),
                Some("Review the docs removal".into())
            ),
        ]
    );
    assert_eq!(docs.rows[0].accessory, None);
    let audit = &groups[2];
    // A task nobody owns has no "Unassigned" agent row.
    assert!(audit.rows.is_empty());
    // An unmanaged root has no orchestrator line.
    assert_eq!(groups[4].heading.detail, None);
    assert!(groups[5].collapsed_by_default);
}

#[test]
fn each_task_gets_the_macs_accessory() {
    let tree = tree();
    let madre = &tree.managers[0].tasks;
    assert_eq!(TaskTreeAccessory::of(&madre[0]), TaskTreeAccessory::Working);
    assert_eq!(
        TaskTreeAccessory::of(&madre[1]),
        TaskTreeAccessory::PullRequest {
            url: "https://github.com/AgentWorkforce/relay/pull/2500".into(),
            tint: PrTint::Passing
        }
    );
    assert_eq!(
        TaskTreeAccessory::of(&madre[1].children[0]),
        TaskTreeAccessory::Waiting(Some("10m".into()))
    );
    assert_eq!(
        TaskTreeAccessory::of(&madre[2]),
        TaskTreeAccessory::Attention(Some("1d".into()))
    );
    assert_eq!(
        TaskTreeAccessory::of(&tree.settled[0]),
        TaskTreeAccessory::PullRequest {
            url: "https://github.com/AgentWorkforce/relay/pull/2490".into(),
            tint: PrTint::Merged
        }
    );
}

#[test]
fn pull_request_tints_follow_the_macs_order() {
    assert_eq!(tint(Some("merged"), Some("failing")), PrTint::Merged);
    assert_eq!(tint(Some("closed"), Some("passing")), PrTint::Neutral);
    assert_eq!(tint(Some("open"), Some("failing")), PrTint::Failing);
    assert_eq!(tint(None, Some("passing")), PrTint::Passing);
    assert_eq!(tint(Some("draft"), Some("pending")), PrTint::Passing);
    assert_eq!(tint(None, None), PrTint::Neutral);
}

#[test]
fn compact_elapsed_reads_like_the_codex_sidebar() {
    assert_eq!(compact_elapsed(59_000), "now");
    assert_eq!(compact_elapsed(22 * 60_000), "22m");
    assert_eq!(compact_elapsed(3 * 3_600_000), "3h");
    assert_eq!(compact_elapsed(86_400_000), "1d");
    assert_eq!(compact_elapsed(-5), "now");
}

#[test]
fn notices_say_why_nothing_shows() {
    let denied = TaskTreeAnswer {
        outcome: TaskTreeOutcome::Denied,
        reason: Some("Not a member".into()),
        ..TaskTreeAnswer::default()
    };
    assert_eq!(
        notice(&denied),
        Some(TaskTreeNotice {
            title: "You can't see this workspace's tasks.".into(),
            detail: Some("Not a member".into())
        })
    );
    let unavailable = TaskTreeAnswer::default();
    assert_eq!(
        notice(&unavailable).unwrap().title,
        "Your Agent Relay server doesn't show agent tasks yet."
    );
    let empty = TaskTreeAnswer {
        outcome: TaskTreeOutcome::Ok,
        ..TaskTreeAnswer::default()
    };
    assert_eq!(notice(&empty).unwrap().title, "No agent tasks yet");
    assert_eq!(notice(&tree()), None);
    let mut unchecked = tree();
    unchecked.visibility = Some("unavailable".into());
    assert!(hides_agents(&unchecked));
    assert!(!hides_agents(&tree()));
}

#[test]
fn the_grouping_is_stored_by_the_macs_names() {
    for grouping in [TaskTreeGrouping::ByAgent, TaskTreeGrouping::ByTask] {
        assert_eq!(TaskTreeGrouping::from_name(grouping.as_str()), grouping);
    }
    assert_eq!(TaskTreeGrouping::ByTask.as_str(), "byTask");
    assert_eq!(
        TaskTreeGrouping::from_name("other"),
        TaskTreeGrouping::ByAgent
    );
}
