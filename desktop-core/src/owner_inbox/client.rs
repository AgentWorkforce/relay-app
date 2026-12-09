//! The site's routes, and reading what they answer.
//!
//! Hosted Cloud and self-hosted Control answer the same JSON; this reads it
//! defensively all the same: an unknown kind, a malformed id or an item no
//! longer pending is skipped, and an unknown severity counts as normal.

use super::*;
use crate::contract::owner_inbox::{OwnerInboxItem, OwnerInboxKind, OwnerInboxSeverity};
use futures_util::future::BoxFuture;

/// Inbox writes must use the sign-in that listed the item, including on retry.
pub(crate) trait InboxAccess: CloudAccess {
    fn post<'a>(
        &'a self,
        principal: &'a Principal,
        path: String,
        body: Value,
    ) -> BoxFuture<'a, Result<Value, CloudError>>;
}

/// The most items one listing asks for (the routes' bound).
pub const LIST_LIMIT: usize = 200;
/// The longest answer the question route takes, in characters.
pub const MAX_ANSWER: usize = 4000;
/// The longest requester name kept, in characters.
const MAX_NAME: usize = 80;

/// `GET` the person's pending items in `workspace`.
pub(super) fn list_path(workspace: &str) -> String {
    format!(
        "/workspaces/{}/delegates/inbox?limit={LIST_LIMIT}",
        segment(workspace)
    )
}

/// `POST {"answer"}` to a question.
pub(super) fn answer_path(workspace: &str, request_id: &str) -> String {
    format!(
        "/workspaces/{}/delegates/inbox/questions/{}",
        segment(workspace),
        segment(request_id)
    )
}

/// `POST {"decision"}` to an approval request.
pub(super) fn decide_path(workspace: &str, request_id: &str) -> String {
    format!(
        "/workspaces/{}/delegates/approval-requests/{}",
        segment(workspace),
        segment(request_id)
    )
}

/// Whether `id` is a well-formed request id of `kind`: `huq_` or `apq_`
/// and 8 to 64 ASCII letters or digits.
pub fn valid_id(kind: OwnerInboxKind, id: &str) -> bool {
    let prefix = match kind {
        OwnerInboxKind::Question => "huq_",
        OwnerInboxKind::Approval => "apq_",
    };
    id.strip_prefix(prefix).is_some_and(|rest| {
        (8..=64).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// A listing: the pending items, sorted, and whether the site holds more.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Listing {
    pub items: Vec<OwnerInboxItem>,
    pub truncated: bool,
}

/// Reads a listing's body; `None` when it is not one.
pub(super) fn listing(body: &Value) -> Option<Listing> {
    let rows = body.get("items")?.as_array()?;
    let mut seen = HashSet::new();
    let mut items: Vec<OwnerInboxItem> = rows
        .iter()
        .filter_map(item)
        .filter(|item| seen.insert(item.request_id.clone()))
        .collect();
    sort(&mut items);
    Some(Listing {
        items,
        truncated: body["truncated"].as_bool().unwrap_or(false),
    })
}

/// Most severe first, then oldest, then by id, as the site orders them.
pub(super) fn sort(items: &mut [OwnerInboxItem]) {
    items.sort_by(|a, b| {
        (a.severity, &a.created_at, &a.request_id).cmp(&(b.severity, &b.created_at, &b.request_id))
    });
}

fn item(row: &Value) -> Option<OwnerInboxItem> {
    let kind = match row["kind"].as_str()? {
        "question" => OwnerInboxKind::Question,
        "approval" => OwnerInboxKind::Approval,
        _ => return None,
    };
    let request_id = row["request_id"].as_str()?;
    if !valid_id(kind, request_id) || row["status"].as_str() != Some("pending") {
        return None;
    }
    Some(OwnerInboxItem {
        kind,
        request_id: request_id.to_string(),
        severity: severity(&row["severity"]),
        requester_name: text(&row["requester"]["name"]).map(|name| bounded(&name, MAX_NAME)),
        requester_agent_id: text(&row["requester"]["agent_id"]),
        question: (kind == OwnerInboxKind::Question)
            .then(|| text(&row["question"]))
            .flatten(),
        actions: row["actions"].as_array().cloned().unwrap_or_default(),
        note: text(&row["note"]),
        single_use: row["single_use"].as_bool(),
        created_at: row["created_at"].as_str().unwrap_or_default().to_string(),
        expires_at: text(&row["expires_at"]),
        alerted: false,
    })
}

fn severity(value: &Value) -> OwnerInboxSeverity {
    match value.as_str() {
        Some("blocking") => OwnerInboxSeverity::Blocking,
        Some("urgent") => OwnerInboxSeverity::Urgent,
        _ => OwnerInboxSeverity::Normal,
    }
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// `text` on one line, at most `max` characters.
pub(super) fn bounded(text: &str, max: usize) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}
