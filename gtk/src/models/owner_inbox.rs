//! Needs your input: the questions and approval requests the person's own
//! agents are waiting on, from desktop-core's `owner_inbox.*`. The Mac's
//! `OwnerInbox.swift` (`RelayDesktopCore`) has the same rules and words.
//!
//! What an item says is shown in this window only: nothing here logs it.

use crate::bridge::{CoreError, Failure};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxChoice, OwnerInboxItem, OwnerInboxKind, OwnerInboxState,
};
use agent_relay_node::relay::protocol::ErrorKind;
use chrono::{DateTime, Utc};

pub const OWNER_INBOX_TITLE: &str = super::SIDEBAR_INBOX;
pub const OWNER_INBOX_SUBTITLE: &str = "Questions and approval requests from your agents.";
pub const OWNER_INBOX_ALL: &str = "All";
pub const OWNER_INBOX_QUESTIONS: &str = "Questions";
pub const OWNER_INBOX_APPROVALS: &str = "Approvals";
pub const OWNER_INBOX_EMPTY: &str = "Nothing needs your input right now.";
pub const OWNER_INBOX_EMPTY_FILTERED: &str = "Nothing of this kind needs your input.";
pub const OWNER_INBOX_LOADING: &str = "Reading what needs your input…";
pub const OWNER_INBOX_OFFLINE: &str =
    "Agent Relay can't reach your inbox right now. What's shown may be out of date.";
pub const OWNER_INBOX_SIGN_IN_AGAIN: &str =
    "Sign in to Agent Relay again to see what needs your input.";
pub const OWNER_INBOX_UNAVAILABLE: &str = "Your workspace doesn't have an inbox yet.";
pub const OWNER_INBOX_TRUNCATED: &str = "There are more than these. Answer some to see the rest.";
pub const OWNER_INBOX_EXPIRED: &str = "Request expired";
pub const OWNER_INBOX_ANSWER_PLACEHOLDER: &str = "Your answer";
pub const OWNER_INBOX_SEND: &str = "Send answer";
pub const OWNER_INBOX_APPROVE: &str = "Approve";
pub const OWNER_INBOX_DENY: &str = "Deny";
pub const OWNER_INBOX_OPEN_SESSION: &str = "Open session";
pub const OWNER_INBOX_SENDING: &str = "Sending…";
pub const OWNER_INBOX_BLOCKING: &str = "Blocking";
pub const OWNER_INBOX_URGENT: &str = "Urgent";
pub const OWNER_INBOX_QUESTION: &str = "Question";
pub const OWNER_INBOX_APPROVAL: &str = "Approval";
pub const OWNER_INBOX_UNKNOWN_AGENT: &str = "An agent";
pub const OWNER_INBOX_ACTIONS: &str = "Wants to run";
pub const OWNER_INBOX_SINGLE_USE: &str = "Approval covers one use.";
pub const OWNER_INBOX_YES: &str = "Yes";
pub const OWNER_INBOX_NO: &str = "No";
pub const OWNER_INBOX_SUBMIT: &str = "Submit";
pub const OWNER_INBOX_OTHER_PLACEHOLDER: &str = "Or type another answer";
pub const OWNER_INBOX_SESSION: &str = "session";

/// The link a notification opens an item with; desktop-core's
/// `owner_inbox::LINK`.
pub const OWNER_INBOX_LINK: &str = agent_relay_desktop_core::owner_inbox::LINK;
/// The conflict an expired item gets; desktop-core's `owner_inbox::EXPIRED`.
const EXPIRED_MESSAGE: &str = agent_relay_desktop_core::owner_inbox::EXPIRED;
/// The longest answer the core takes.
pub const OWNER_INBOX_MAX_ANSWER: usize = 4000;

/// Which items the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnerInboxFilter {
    #[default]
    All,
    Questions,
    Approvals,
}

impl OwnerInboxFilter {
    pub const ALL: [OwnerInboxFilter; 3] = [
        OwnerInboxFilter::All,
        OwnerInboxFilter::Questions,
        OwnerInboxFilter::Approvals,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OwnerInboxFilter::All => OWNER_INBOX_ALL,
            OwnerInboxFilter::Questions => OWNER_INBOX_QUESTIONS,
            OwnerInboxFilter::Approvals => OWNER_INBOX_APPROVALS,
        }
    }

    pub fn shows(self, kind: OwnerInboxKind) -> bool {
        match self {
            OwnerInboxFilter::All => true,
            OwnerInboxFilter::Questions => kind == OwnerInboxKind::Question,
            OwnerInboxFilter::Approvals => kind == OwnerInboxKind::Approval,
        }
    }
}

/// What a failed answer or decision means for the item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerInboxOutcome {
    /// Answered or decided elsewhere, or gone: it leaves the list.
    Leave,
    /// It expired: "Request expired", and the list is read again.
    Expired,
    /// It stays; the sentence says why.
    Failed(String),
}

/// What the window knows of the inbox, for the account shown now.
#[derive(Clone, Debug, Default)]
pub struct OwnerInboxData {
    items: Vec<OwnerInboxItem>,
    count: usize,
    /// The core's `status`; empty until read.
    pub status: String,
    pub truncated: bool,
    revision: Option<u64>,
    // Local action/read ordering; a core restart can reset its revision.
    read_epoch: u64,
    pub filter: OwnerInboxFilter,
    pub show_earlier: bool,
    /// The item opened in place.
    pub open: Option<String>,
    /// An item to open with the next listing (a notification's).
    pub wanted: Option<String>,
    /// The item an answer or decision is being sent for.
    pub sending: Option<String>,
    /// "Request expired", or why the last action failed.
    pub notice: Option<String>,
    /// The choices ticked on the open multi-select question, by id.
    pub picked: Vec<String>,
}

impl OwnerInboxData {
    /// Takes the core's state; true when what the window shows changed.
    /// Signed out, it holds nothing and counts nothing.
    pub fn apply(&mut self, state: OwnerInboxState) -> bool {
        let signed_out = !state.signed_in || state.status == "signed_out";
        if signed_out {
            let changed = !self.items.is_empty() || self.count != 0 || self.status != state.status;
            self.clear();
            self.status = state.status;
            return changed;
        }
        // Revisions are process-local. The controller uses read_epoch to
        // discard reads started before a settled action, including errors.
        let mut items = state.items;
        sort(&mut items);
        let changed = self.revision != Some(state.revision)
            || self.status != state.status
            || self.items != items
            || self.count != state.count as usize
            || self.truncated != state.truncated;
        self.revision = Some(state.revision);
        self.status = state.status;
        self.truncated = state.truncated;
        self.count = state.count as usize;
        self.items = items;
        // A notification's item opens with the first listing after its
        // click; one no longer listed was settled elsewhere.
        if let Some(wanted) = self.wanted.take() {
            self.open_item(&wanted);
        }
        if self
            .open
            .as_ref()
            .is_some_and(|open| self.item(open).is_none())
        {
            self.open = None;
            self.picked.clear();
        }
        changed
    }

    /// Forgets everything: sign-out, or another account or workspace.
    pub fn clear(&mut self) {
        let read_epoch = self.read_epoch.wrapping_add(1);
        *self = OwnerInboxData {
            read_epoch,
            ..OwnerInboxData::default()
        };
    }

    /// Captured by a status read; settling an action or clearing invalidates it.
    pub fn read_epoch(&self) -> u64 {
        self.read_epoch
    }

    /// Applies only a read begun in the current local action/owner scope.
    pub fn apply_read(&mut self, epoch: u64, state: OwnerInboxState) -> bool {
        epoch == self.read_epoch && self.apply(state)
    }

    /// The sidebar row's count.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The listed items the filter shows: most severe first, then oldest.
    pub fn shown(&self) -> Vec<&OwnerInboxItem> {
        let folded = if self.show_earlier {
            Default::default()
        } else {
            self.earlier()
        };
        self.items
            .iter()
            .filter(|item| {
                self.filter.shows(item.kind) && !folded.contains(item.request_id.as_str())
            })
            .collect()
    }

    pub fn earlier_count(&self) -> usize {
        self.earlier().len()
    }

    // Fold only in the list. Keep pending counts, notification targets and drafts.
    fn earlier(&self) -> std::collections::HashSet<&str> {
        let mut ids = std::collections::HashSet::new();
        if !self.filter.shows(OwnerInboxKind::Question) {
            return ids;
        }
        let mut latest = std::collections::BTreeMap::new();
        for item in self
            .items
            .iter()
            .rev()
            .filter(|i| i.kind == OwnerInboxKind::Question)
        {
            let Some(agent) = item.requester_agent_id.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let time = latest
                .entry((item.severity, agent))
                .or_insert(item.created_at.as_str());
            let id = item.request_id.as_str();
            if *time > item.created_at.as_str()
                && self.open.as_deref() != Some(id)
                && self.sending.as_deref() != Some(id)
            {
                ids.insert(id);
            }
        }
        ids
    }

    pub fn item(&self, request_id: &str) -> Option<&OwnerInboxItem> {
        self.items.iter().find(|item| item.request_id == request_id)
    }

    /// Opens a listed item in place, showing every kind when the filter
    /// would hide it; false when it is not listed.
    pub fn open_item(&mut self, request_id: &str) -> bool {
        let Some(kind) = self.item(request_id).map(|item| item.kind) else {
            return false;
        };
        if !self.filter.shows(kind) {
            self.filter = OwnerInboxFilter::All;
        }
        if self.open.as_deref() != Some(request_id) {
            self.picked.clear();
        }
        self.open = Some(request_id.to_string());
        self.notice = None;
        true
    }

    /// An answered or decided item leaves the list at once.
    pub fn settle(&mut self, request_id: &str) {
        self.read_epoch = self.read_epoch.wrapping_add(1);
        let before = self.items.len();
        self.items.retain(|item| item.request_id != request_id);
        if self.items.len() < before {
            self.count = self.count.saturating_sub(1);
        }
        if self.open.as_deref() == Some(request_id) {
            self.open = None;
            self.picked.clear();
        }
        if self.sending.as_deref() == Some(request_id) {
            self.sending = None;
        }
    }

    /// Ticks or unticks one of the open question's choices.
    pub fn toggle_choice(&mut self, choice_id: &str) {
        if let Some(at) = self.picked.iter().position(|id| id == choice_id) {
            self.picked.remove(at);
        } else {
            self.picked.push(choice_id.to_string());
        }
    }

    /// Takes a failed answer or decision.
    pub fn failed(&mut self, request_id: &str, error: &CoreError) -> OwnerInboxOutcome {
        self.read_epoch = self.read_epoch.wrapping_add(1);
        let outcome = outcome(error);
        if self.sending.as_deref() == Some(request_id) {
            self.sending = None;
        }
        match &outcome {
            OwnerInboxOutcome::Leave => self.settle(request_id),
            OwnerInboxOutcome::Expired => {
                self.settle(request_id);
                self.notice = Some(OWNER_INBOX_EXPIRED.into());
            }
            OwnerInboxOutcome::Failed(message) => self.notice = Some(message.clone()),
        }
        outcome
    }

    /// The sentence that stands for the list when the core says why it
    /// has none, or that it may be stale.
    pub fn status_note(&self) -> Option<&'static str> {
        match self.status.as_str() {
            "" | "loading" => Some(OWNER_INBOX_LOADING),
            "offline" => Some(OWNER_INBOX_OFFLINE),
            "sign_in_again" => Some(OWNER_INBOX_SIGN_IN_AGAIN),
            "unavailable" => Some(OWNER_INBOX_UNAVAILABLE),
            _ => None,
        }
    }
}

/// Most severe first, then oldest, then by id; the core sends them so.
pub fn sort(items: &mut [OwnerInboxItem]) {
    items.sort_by(|a, b| {
        (a.severity, &a.created_at, &a.request_id).cmp(&(b.severity, &b.created_at, &b.request_id))
    });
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

/// What a failed answer or decision means.
pub fn outcome(error: &CoreError) -> OwnerInboxOutcome {
    match error.failure {
        Failure::Core(ErrorKind::Conflict) if error.message == EXPIRED_MESSAGE => {
            OwnerInboxOutcome::Expired
        }
        Failure::Core(ErrorKind::Conflict | ErrorKind::NotFound) => OwnerInboxOutcome::Leave,
        _ => OwnerInboxOutcome::Failed(error.message.clone()),
    }
}

/// Whether the item's own expiry has passed; `None` never expires.
pub fn owner_inbox_expired(item: &OwnerInboxItem, now: DateTime<Utc>) -> bool {
    item.expires_at
        .as_deref()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| at <= now)
}

/// Local creation time for a question or approval, independent of expiry.
pub fn owner_inbox_requested_at<Tz: chrono::TimeZone>(
    item: &OwnerInboxItem,
    zone: &Tz,
) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let at = DateTime::parse_from_rfc3339(&item.created_at).ok()?;
    super::time::dated_clock(Some(at.timestamp_millis()), zone)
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

/// Who asked.
pub fn owner_inbox_requester(item: &OwnerInboxItem) -> &str {
    item.requester_name
        .as_deref()
        .unwrap_or(OWNER_INBOX_UNKNOWN_AGENT)
}

/// Whether an answer can be sent: 1 to 4000 characters, not only spaces.
pub fn owner_inbox_answer_ok(answer: &str) -> bool {
    !answer.trim().is_empty() && answer.chars().count() <= OWNER_INBOX_MAX_ANSWER
}

/// How a question is answered in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerInboxAnswerStyle<'a> {
    /// In words only, as before choices.
    Text,
    /// An exact yes/no pair: big Yes and No buttons.
    YesNo {
        yes: &'a OwnerInboxChoice,
        no: &'a OwnerInboxChoice,
    },
    /// One button per choice, in order; a tap answers.
    Pick,
    /// A tick box per choice and Submit.
    Tick,
}

/// The choice-id pairs that read as yes and no. Only ids decide: a label
/// is the agent's free text.
const YES_NO_IDS: [(&str, &str); 3] = [("yes", "no"), ("approve", "deny"), ("allow", "deny")];

/// How `item` is answered: its choices decide, and a question without
/// any is answered in words. `allow_other` adds the text field to any of
/// them. The Mac's `OwnerInbox.answerStyle` matches.
pub fn owner_inbox_answer_style(item: &OwnerInboxItem) -> OwnerInboxAnswerStyle<'_> {
    if item.kind != OwnerInboxKind::Question || item.choices.is_empty() {
        return OwnerInboxAnswerStyle::Text;
    }
    if item.multi_select {
        return OwnerInboxAnswerStyle::Tick;
    }
    if let [first, second] = item.choices.as_slice() {
        let (a, b) = (
            first.id.to_ascii_lowercase(),
            second.id.to_ascii_lowercase(),
        );
        for (yes, no) in YES_NO_IDS {
            if a == yes && b == no {
                return OwnerInboxAnswerStyle::YesNo {
                    yes: first,
                    no: second,
                };
            }
            if a == no && b == yes {
                return OwnerInboxAnswerStyle::YesNo {
                    yes: second,
                    no: first,
                };
            }
        }
    }
    OwnerInboxAnswerStyle::Pick
}

/// Where the question was asked: "Codex · session 019b2f4e… · Bash ·
/// relay-app". `None` when the site said nothing. The Mac's
/// `OwnerInbox.sourceLine` matches.
pub fn owner_inbox_source_line(item: &OwnerInboxItem) -> Option<String> {
    let source = item.source.as_ref()?;
    let mut parts = Vec::new();
    if let Some(harness) = &source.harness {
        parts.push(owner_inbox_harness_name(harness));
    }
    if let Some(session) = &source.session_id {
        let short: String = session.chars().take(8).collect();
        let more = if session.chars().count() > 8 {
            "…"
        } else {
            ""
        };
        parts.push(format!("{OWNER_INBOX_SESSION} {short}{more}"));
    }
    parts.extend(source.tool.clone());
    parts.extend(source.cwd_label.clone());
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A harness as people name it; one this build does not know, as sent.
pub fn owner_inbox_harness_name(harness: &str) -> String {
    let known = match harness
        .to_ascii_lowercase()
        .replace(['-', ' '], "_")
        .as_str()
    {
        "codex" => "Codex",
        "claude" | "claude_code" => "Claude Code",
        "cursor" => "Cursor",
        "copilot" => "Copilot",
        "devin" => "Devin",
        "gemini" => "Gemini",
        "grok" => "Grok",
        "opencode" | "open_code" => "OpenCode",
        "antigravity" => "Antigravity",
        _ => return harness.to_string(),
    };
    known.to_string()
}

#[cfg(test)]
#[path = "owner_inbox_tests.rs"]
mod tests;
