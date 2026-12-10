//! Admitted work-group traversals projected into topics.
use super::*;
use agent_relay_desktop_core::contract::work_groups::{WorkGroupsAnswer, WorkGroupsOutcome};

impl WorkGroupTopic {
    /// The topics a `work_groups.read` answer gives for `workspace`, or
    /// `None` for an unavailable or denied read, or pages that are not one
    /// consistent traversal. The caller keeps its unavailable/session view.
    pub fn from_answer(answer: &WorkGroupsAnswer, workspace: &str) -> Option<Vec<Self>> {
        Self::from_answer_at(answer, workspace, Utc::now())
    }

    pub(super) fn from_answer_at(
        answer: &WorkGroupsAnswer,
        workspace: &str,
        now: DateTime<Utc>,
    ) -> Option<Vec<Self>> {
        if answer.outcome != WorkGroupsOutcome::Ok {
            return None;
        }
        let v2 = match answer.negotiated_contract {
            None => false,
            Some(2) => true,
            _ => return None,
        };
        let expected = if v2 {
            "session-intel-work-groups/2"
        } else {
            WORK_GROUPS_CONTRACT
        };
        let pages = answer
            .pages
            .iter()
            .map(|page| serde_json::from_value::<WorkGroupsPage>(page.clone()))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        if pages.iter().any(|page| page.contract != expected) {
            return None;
        }
        let labels = v2
            && pages
                .first()
                .and_then(|page| page.labels.as_ref())
                .and_then(|labels| labels["state"].as_str())
                == Some("on");
        work_groups_traversal(&pages, workspace)
            .ok()
            .map(|groups| Self::list_at(&groups, now, labels))
    }

    /// Open requests first, then open and unknown work, finished work last;
    /// otherwise the pipeline's own order.
    pub fn list(groups: &[WorkGroup]) -> Vec<Self> {
        Self::list_at(groups, Utc::now(), false)
    }

    fn list_at(groups: &[WorkGroup], now: DateTime<Utc>, labels: bool) -> Vec<Self> {
        let rank = |topic: &Self| {
            if topic.open_requests > 0 {
                0
            } else if topic.state == WorkGroupState::Completed {
                2
            } else {
                1
            }
        };
        let mut topics: Vec<Self> = groups
            .iter()
            .filter(|group| group.kind != "semantic")
            .map(|group| Self::with_generated_labels(group, now, labels))
            .collect();
        topics.sort_by_key(rank);
        topics
    }
}
