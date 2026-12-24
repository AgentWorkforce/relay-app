//! The site's routes, and reading what they answer.
//!
//! Hosted Cloud and self-hosted Control answer the same JSON; this reads it
//! defensively all the same: an unknown kind, a malformed id or an item no
//! longer pending is skipped, and an unknown severity counts as normal.

use super::*;
use crate::contract::owner_inbox::{
    OwnerInboxChoice, OwnerInboxItem, OwnerInboxKind, OwnerInboxSeverity, OwnerInboxSource,
};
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
/// The most choices a question offers; more are not read.
pub const MAX_CHOICES: usize = 10;
/// The longest choice label kept, in characters.
const MAX_LABEL: usize = 200;
/// The longest choice description kept, in characters.
const MAX_DESCRIPTION: usize = 1000;
/// The longest source part kept, in characters.
const MAX_SOURCE: usize = 120;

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
    let question = kind == OwnerInboxKind::Question;
    let offered = if question {
        choices(&row["choices"])
    } else {
        Some(Vec::new())
    };
    let choices_unreadable = offered.is_none();
    let choices = offered.unwrap_or_default();
    Some(OwnerInboxItem {
        kind,
        request_id: request_id.to_string(),
        severity: severity(&row["severity"]),
        requester_name: text(&row["requester"]["name"]).map(|name| bounded(&name, MAX_NAME)),
        requester_agent_id: text(&row["requester"]["agent_id"]),
        question: question.then(|| text(&row["question"])).flatten().map(|text| visible(&text)),
        multi_select: !choices.is_empty() && row["multi_select"].as_bool() == Some(true),
        allow_other: question && !choices_unreadable && row["allow_other"].as_bool() == Some(true),
        choices,
        choices_unreadable,
        source: question.then(|| source(&row["source"])).flatten(),
        actions: row["actions"].as_array().cloned().unwrap_or_default(),
        note: text(&row["note"]).map(|text| visible(&text)),
        single_use: row["single_use"].as_bool(),
        created_at: row["created_at"].as_str().unwrap_or_default().to_string(),
        expires_at: text(&row["expires_at"]),
        alerted: false,
    })
}

/// Whether `id` can be a choice's id: 1 to 64 ASCII letters, digits, `_`
/// or `-`.
pub fn valid_choice_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A question's choices, in order; empty when it offers none. Read
/// defensively: anything but a list of two to [`MAX_CHOICES`] well-formed
/// choices with distinct ids is `None`, never a guess at what the agent
/// offered. The site refuses words for such a question, so the apps say it
/// cannot be answered here. The iOS app's `structuredChoices` matches.
fn choices(value: &Value) -> Option<Vec<OwnerInboxChoice>> {
    if value.is_null() {
        return Some(Vec::new());
    }
    let rows = value.as_array()?;
    if rows.is_empty() {
        return Some(Vec::new());
    }
    if !(2..=MAX_CHOICES).contains(&rows.len()) {
        return None;
    }
    let mut seen = HashSet::new();
    let mut choices = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row["id"].as_str().filter(|id| valid_choice_id(id))?;
        let label = text(&row["label"])?;
        if !seen.insert(id) {
            return None;
        }
        choices.push(OwnerInboxChoice {
            id: id.to_string(),
            label: visible(&bounded(&label, MAX_LABEL)),
            description: text(&row["description"])
                .map(|text| visible(&bounded(&text, MAX_DESCRIPTION))),
        });
    }
    Some(choices)
}

/// Where a question was asked; `None` when nothing usable was sent.
fn source(value: &Value) -> Option<OwnerInboxSource> {
    let part = |key: &str| text(&value[key]).map(|text| visible(&bounded(&text, MAX_SOURCE)));
    let source = OwnerInboxSource {
        harness: part("harness"),
        session_id: part("session_id"),
        tool: part("tool"),
        cwd_label: part("cwd_label"),
    };
    (source != OwnerInboxSource::default()).then_some(source)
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

/// `text` with its bidi format controls written out (`\u{202E}`), so they
/// cannot reorder what a person reads before answering. The iOS app's
/// `OwnerApprovalText.visible` matches.
pub(super) fn visible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        {
            shown.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            shown.push(c);
        }
    }
    shown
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
