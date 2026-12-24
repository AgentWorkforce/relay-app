//! What an Inbox request says: its actions, its title, who asked, and the
//! order the list shows requests in.

use super::{OWNER_INBOX_LINK, OWNER_INBOX_MAX_ANSWER, OWNER_INBOX_UNKNOWN_AGENT};
use super::owner_inbox_expired;
use agent_relay_desktop_core::owner_inbox::client::visible;
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxItem, OwnerInboxSeverity};
use chrono::{DateTime, Utc};

/// One row of "Wants to": what kind of action, on what, and its conditions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerInboxAction {
    pub verb: String,
    pub target: String,
    pub note: Option<String>,
}

impl OwnerInboxAction {
    /// `{class, target, conditions?}` from Agent Relay; anything else keeps
    /// the words it carries, and as a last resort its JSON. Bidi controls
    /// are written out, so what is approved reads as it is.
    pub fn new(action: &serde_json::Value) -> OwnerInboxAction {
        let sent = OwnerInboxAction::as_sent(action);
        OwnerInboxAction {
            verb: visible(&sent.verb),
            target: visible(&sent.target),
            note: sent.note.as_deref().map(visible),
        }
    }

    fn as_sent(action: &serde_json::Value) -> OwnerInboxAction {
        let Some(fields) = action.as_object() else {
            return OwnerInboxAction {
                verb: String::new(),
                target: owner_inbox_action_text(action),
                note: None,
            };
        };
        let text = |key: &str| {
            fields
                .get(key)
                .and_then(|value| value.as_str())
                .filter(|value| !value.is_empty())
        };
        let verb = text("class").or_else(|| text("kind")).map(verb).unwrap_or_default();
        let target = text("target")
            .or_else(|| text("command"))
            .map(str::to_string)
            .unwrap_or_else(|| owner_inbox_action_text(action));
        let note = fields
            .get("conditions")
            .and_then(|value| value.as_object())
            .filter(|conditions| !conditions.is_empty())
            .map(|conditions| {
                let mut keys: Vec<&String> = conditions.keys().collect();
                keys.sort();
                keys.into_iter()
                    .map(|key| match conditions[key].as_str() {
                        Some(value) => format!("{key}: {value}"),
                        None => key.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            });
        OwnerInboxAction { verb, target, note }
    }

    /// "Push owner/repo:branch@sha".
    pub fn sentence(&self) -> String {
        if self.verb.is_empty() {
            self.target.clone()
        } else {
            format!("{} {}", self.verb, self.target)
        }
    }
}

/// `push` reads "Push", `secret_write` reads "Secret write".
fn verb(kind: &str) -> String {
    let words = kind.replace(['_', '-'], " ");
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Most severe first, then oldest, then by id; the core sends them so.
pub fn sort(items: &mut [OwnerInboxItem]) {
    items.sort_by(|a, b| {
        (a.severity, &a.created_at, &a.request_id).cmp(&(b.severity, &b.created_at, &b.request_id))
    });
}

/// Urgent first, then the order they arrived in; the requests of one agent
/// stay together, after that agent's first.
pub fn ordered(items: &[OwnerInboxItem]) -> Vec<&OwnerInboxItem> {
    let mut sorted: Vec<&OwnerInboxItem> = items.iter().collect();
    sorted.sort_by(|a, b| {
        (a.severity, &a.created_at, &a.request_id).cmp(&(b.severity, &b.created_at, &b.request_id))
    });
    let key = |item: &OwnerInboxItem| match item.requester_agent_id.as_deref() {
        Some(agent) if !agent.is_empty() => format!("agent:{agent}"),
        _ => format!("item:{}", item.request_id),
    };
    let mut order: Vec<String> = Vec::new();
    let mut groups: std::collections::HashMap<String, Vec<&OwnerInboxItem>> = Default::default();
    for item in sorted {
        let key = key(item);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(item);
    }
    order
        .into_iter()
        .flat_map(|key| groups.remove(&key).unwrap_or_default())
        .collect()
}

/// A question's text, or the first action asked for, on one line.
pub fn owner_inbox_title(item: &OwnerInboxItem) -> String {
    item.question
        .clone()
        .or_else(|| {
            item.actions
                .first()
                .map(|action| OwnerInboxAction::new(action).sentence())
        })
        .or_else(|| item.note.clone())
        .unwrap_or_default()
        .split('\n')
        .next()
        .unwrap_or_default()
        .to_string()
}

pub fn owner_inbox_actions(item: &OwnerInboxItem) -> Vec<OwnerInboxAction> {
    item.actions.iter().map(OwnerInboxAction::new).collect()
}

/// Blocking and urgent requests show the amber mark.
pub fn owner_inbox_urgent(item: &OwnerInboxItem) -> bool {
    matches!(
        item.severity,
        OwnerInboxSeverity::Blocking | OwnerInboxSeverity::Urgent
    )
}

/// The request as the core sent it, for Raw request, with bidi controls
/// written out.
pub fn owner_inbox_raw(item: &OwnerInboxItem) -> String {
    visible(&serde_json::to_string_pretty(item).unwrap_or_default())
}

/// Whether a held decision may still be sent: the request is still listed,
/// unchanged in every field but notification delivery, and has not expired.
pub fn owner_inbox_still_as_shown(
    shown: &OwnerInboxItem,
    current: Option<&OwnerInboxItem>,
    now: DateTime<Utc>,
) -> bool {
    current.is_some_and(|current| {
        let mut request = current.clone();
        request.alerted = shown.alerted;
        request == *shown
    }) && !owner_inbox_expired(shown, now)
}

/// The item a notification's link opens.
pub fn owner_inbox_link_item(link: &str) -> Option<&str> {
    let id = link.strip_prefix(OWNER_INBOX_LINK)?;
    let (prefix, rest) = id.split_at_checked(4)?;
    let known = matches!(prefix, "huq_" | "apq_");
    let well_formed =
        (8..=64).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_alphanumeric());
    (known && well_formed).then_some(id)
}

/// An approval request's action, as words.
pub fn owner_inbox_action_text(action: &serde_json::Value) -> String {
    match action {
        serde_json::Value::String(text) => text.clone(),
        other => ["summary", "description", "label", "command"]
            .iter()
            .find_map(|key| other.get(key).and_then(|value| value.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    }
}

/// Who asked, as shown: bidi controls are written out. Matching a session
/// uses `requester_name` itself.
pub fn owner_inbox_requester(item: &OwnerInboxItem) -> String {
    visible(item.requester_name.as_deref().unwrap_or(OWNER_INBOX_UNKNOWN_AGENT))
}

/// Whether an answer can be sent: 1 to 4000 characters, not only spaces.
pub fn owner_inbox_answer_ok(answer: &str) -> bool {
    !answer.trim().is_empty() && answer.chars().count() <= OWNER_INBOX_MAX_ANSWER
}
