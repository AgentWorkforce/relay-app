//! Needs your input: the questions and approval requests the person's own
//! agents are waiting on, from desktop-core's `owner_inbox.*`. The Mac's
//! `OwnerInbox.swift` (`RelayDesktopCore`) has the same rules and words.
//!
//! What an item says is shown in this window only: nothing here logs it.

use crate::bridge::{CoreError, Failure};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxChoice, OwnerInboxItem, OwnerInboxKind, OwnerInboxSeverity, OwnerInboxState,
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

// The Inbox card from the desktop design (Part B §1), drawn from what a
// request carries today; the Mac's `OwnerInboxCardCopy`.
pub const OWNER_INBOX_SEARCH: &str = "Search requests";
pub const OWNER_INBOX_CLEAR_SEARCH: &str = "Clear search";
pub const OWNER_INBOX_WAITING: &str = "Waiting";
pub const OWNER_INBOX_DONE: &str = "Done";
pub const OWNER_INBOX_NOTHING_WAITING: &str = "Nothing waiting on you";
pub const OWNER_INBOX_NOTHING_WAITING_DETAIL: &str =
    "To see what you decided, pick Done in the filter.";
pub const OWNER_INBOX_NOTHING_DECIDED: &str = "Nothing decided yet";
pub const OWNER_INBOX_COUNTS_AS_DENY: &str = "Counts as Deny when time runs out";
pub const OWNER_INBOX_SEE_IN_SESSION: &str = "See it in the session";
pub const OWNER_INBOX_WANTS_TO: &str = "Wants to";
pub const OWNER_INBOX_DETAILS: &str = "Details";
pub const OWNER_INBOX_ASKED: &str = "Asked";
pub const OWNER_INBOX_COVERS: &str = "Covers";
pub const OWNER_INBOX_ONE_USE: &str = "One use";
pub const OWNER_INBOX_REQUEST: &str = "Request";
pub const OWNER_INBOX_RAW_REQUEST: &str = "Raw request";
pub const OWNER_INBOX_SHOW: &str = "Show";
pub const OWNER_INBOX_HIDE: &str = "Hide";
pub const OWNER_INBOX_YOUR_ANSWER: &str = "Your answer";
pub const OWNER_INBOX_TYPE_ANSWER: &str = "Type your answer";
pub const OWNER_INBOX_SEND_SHORT: &str = "Send";
pub const OWNER_INBOX_APPROVED: &str = "Approved";
pub const OWNER_INBOX_DENIED: &str = "Denied";
pub const OWNER_INBOX_ANSWERED: &str = "Answered";
pub const OWNER_INBOX_UNDO: &str = "Undo";
pub const OWNER_INBOX_CHANGED: &str =
    "This request changed before your decision was sent. Read it again before deciding.";
pub const OWNER_INBOX_FILTER: &str = "Show";
/// How long a decision waits for Undo before it is sent (Part B §1.7).
pub const OWNER_INBOX_UNDO_WINDOW: std::time::Duration = std::time::Duration::from_secs(5);

pub fn owner_inbox_no_matches(query: &str) -> String {
    format!("No matches for \u{201C}{query}\u{201D}")
}

pub fn owner_inbox_expires(clock: &str) -> String {
    format!("Expires {clock}")
}

pub fn owner_inbox_minutes_left(minutes: i64) -> String {
    format!("{minutes} min left")
}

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

/// Waiting shows the open requests, Done what was decided in this window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnerInboxTab {
    #[default]
    Waiting,
    Done,
}

impl OwnerInboxTab {
    pub const ALL: [OwnerInboxTab; 2] = [OwnerInboxTab::Waiting, OwnerInboxTab::Done];

    pub fn label(self) -> &'static str {
        match self {
            OwnerInboxTab::Waiting => OWNER_INBOX_WAITING,
            OwnerInboxTab::Done => OWNER_INBOX_DONE,
        }
    }
}

/// What a decision was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerInboxOutcomeWord {
    Approved,
    Denied,
    Answered,
}

impl OwnerInboxOutcomeWord {
    pub fn label(self) -> &'static str {
        match self {
            OwnerInboxOutcomeWord::Approved => OWNER_INBOX_APPROVED,
            OwnerInboxOutcomeWord::Denied => OWNER_INBOX_DENIED,
            OwnerInboxOutcomeWord::Answered => OWNER_INBOX_ANSWERED,
        }
    }
}

/// A decision held for the Undo window before it is sent.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnerInboxHeld {
    /// The request as it was shown when decided.
    pub item: OwnerInboxItem,
    pub outcome: OwnerInboxOutcomeWord,
    /// The answer as shown: typed, or the picked choices' labels.
    pub answer: Option<String>,
    /// The picked choices, by id; empty for a typed answer.
    pub choice_ids: Vec<String>,
    /// Tells one hold from the next, so a stale timer sends nothing.
    pub token: u64,
}

/// The request card at the top of a session (spec Part B §2), as
/// `SessionRequestBanner` in OwnerInboxCard.swift.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnerInboxBanner {
    /// The one the session was opened from while it waits, otherwise the
    /// session's first open request.
    pub item: OwnerInboxItem,
    /// The session's other open requests.
    pub more: usize,
    /// The session was opened from this request in the Inbox.
    pub from_inbox: bool,
}

pub const SESSION_REQUEST_WAITING_APPROVAL: &str = "Waiting for your approval";
pub const SESSION_REQUEST_WAITING_ANSWER: &str = "Waiting for your answer";
pub const SESSION_REQUEST_URGENT: &str = "Urgent";
pub const SESSION_REQUEST_DETAILS: &str = "Details";
pub const SESSION_REQUEST_ANSWER_IN_INBOX: &str = "Answer in Inbox";
pub const SESSION_REQUEST_BACK: &str = "Back to the approval in Inbox";

/// `+{n} more in Inbox`.
pub fn session_request_more(count: usize) -> String {
    format!("+{count} more in Inbox")
}

/// A decision sent from this window.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnerInboxDone {
    pub item: OwnerInboxItem,
    pub outcome: OwnerInboxOutcomeWord,
    pub answer: Option<String>,
    pub at: DateTime<Utc>,
}

/// One row of "Wants to": what kind of action, on what, and its conditions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerInboxAction {
    pub verb: String,
    pub target: String,
    pub note: Option<String>,
}

impl OwnerInboxAction {
    /// `{class, target, conditions?}` from Agent Relay; anything else keeps
    /// the words it carries, and as a last resort its JSON.
    pub fn new(action: &serde_json::Value) -> OwnerInboxAction {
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
    // Changes only with the account: a held decision from before is dropped.
    owner_epoch: u64,
    pub filter: OwnerInboxFilter,
    /// Search requests: the agent's name or the title, any case.
    pub search: String,
    /// Waiting or Done.
    pub tab: OwnerInboxTab,
    /// A decision waiting out the Undo window; its request leaves Waiting.
    held: Option<OwnerInboxHeld>,
    /// What this window decided, newest first.
    done: Vec<OwnerInboxDone>,
    holds: u64,
    /// The item opened in place.
    pub open: Option<String>,
    /// An item to open with the next listing (a notification's).
    pub wanted: Option<String>,
    /// The item an answer or decision is being sent for.
    pub sending: Option<String>,
    /// "Request expired", or why the last action failed.
    pub notice: Option<String>,
    /// The choices ticked on the open multi-select question, by id. Read
    /// them with `picked()`: they belong to the request they were ticked on.
    pub picked: Vec<String>,
    picked_for: Option<String>,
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
        let owner_epoch = self.owner_epoch.wrapping_add(1);
        *self = OwnerInboxData {
            read_epoch,
            owner_epoch,
            ..OwnerInboxData::default()
        };
    }

    /// Bumped by `clear`: a held decision from before it is not sent.
    pub fn owner_epoch(&self) -> u64 {
        self.owner_epoch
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

    /// Waiting: urgent first, then oldest, each agent's requests together;
    /// the kind filter and search apply, and a held or sending request is
    /// left out.
    pub fn shown(&self) -> Vec<&OwnerInboxItem> {
        self.waiting(self.filter)
    }

    fn waiting(&self, kind: OwnerInboxFilter) -> Vec<&OwnerInboxItem> {
        let held = self.held.as_ref().map(|held| held.item.request_id.as_str());
        let sending = self.sending.as_deref();
        ordered(&self.items)
            .into_iter()
            .filter(|item| {
                let id = Some(item.request_id.as_str());
                kind.shows(item.kind) && held != id && sending != id && self.matches(item)
            })
            .collect()
    }

    /// Done, newest first, with the same filter and search.
    pub fn decided(&self) -> Vec<&OwnerInboxDone> {
        self.done_of(self.filter)
    }

    fn done_of(&self, kind: OwnerInboxFilter) -> Vec<&OwnerInboxDone> {
        self.done
            .iter()
            .filter(|done| kind.shows(done.item.kind) && self.matches(&done.item))
            .collect()
    }

    /// How many a tab holds for a kind, for the filter menu.
    pub fn tab_count(&self, tab: OwnerInboxTab, kind: OwnerInboxFilter) -> usize {
        match tab {
            OwnerInboxTab::Waiting => self.waiting(kind).len(),
            OwnerInboxTab::Done => self.done_of(kind).len(),
        }
    }

    fn matches(&self, item: &OwnerInboxItem) -> bool {
        let query = self.search.trim().to_lowercase();
        query.is_empty()
            || owner_inbox_requester(item).to_lowercase().contains(&query)
            || owner_inbox_title(item).to_lowercase().contains(&query)
    }

    pub fn held(&self) -> Option<&OwnerInboxHeld> {
        self.held.as_ref()
    }

    /// A session's open requests (spec Part B §2), in Inbox order, whatever
    /// the Inbox's own search and filter; a held, sending or expired request
    /// is left out. Matched by the agent's relay name, any case.
    pub fn waiting_from(&self, agent: Option<&str>, now: DateTime<Utc>) -> Vec<&OwnerInboxItem> {
        let Some(name) = agent.map(str::trim).filter(|name| !name.is_empty()) else {
            return Vec::new();
        };
        let held = self.held.as_ref().map(|held| held.item.request_id.as_str());
        let sending = self.sending.as_deref();
        ordered(&self.items)
            .into_iter()
            .filter(|item| {
                let id = Some(item.request_id.as_str());
                held != id
                    && sending != id
                    && item
                        .requester_name
                        .as_deref()
                        .is_some_and(|requester| requester.eq_ignore_ascii_case(name))
                    && !owner_inbox_expired(item, now)
            })
            .collect()
    }

    /// What a session's request card shows, or none when nothing waits.
    pub fn banner(
        &self,
        agent: Option<&str>,
        origin: Option<&str>,
        now: DateTime<Utc>,
    ) -> Option<OwnerInboxBanner> {
        let open = self.waiting_from(agent, now);
        let came = origin.and_then(|id| open.iter().find(|item| item.request_id == id));
        let item = came.or(open.first())?;
        Some(OwnerInboxBanner {
            item: (*item).clone(),
            more: open.len() - 1,
            from_inbox: came.is_some(),
        })
    }

    /// The decision held for one of a session's requests, for the
    /// just-decided row with Undo.
    pub fn held_decision(&self, agent: Option<&str>) -> Option<&OwnerInboxHeld> {
        let name = agent?;
        self.held.as_ref().filter(|held| {
            held.item
                .requester_name
                .as_deref()
                .is_some_and(|requester| requester.eq_ignore_ascii_case(name))
        })
    }

    /// The request the detail shows: the one opened, or the first listed.
    pub fn selected(&self) -> Option<String> {
        let ids = self.ids();
        self.open
            .clone()
            .filter(|open| ids.contains(open))
            .or_else(|| ids.first().cloned())
    }

    fn ids(&self) -> Vec<String> {
        match self.tab {
            OwnerInboxTab::Waiting => self.shown().iter().map(|i| i.request_id.clone()).collect(),
            OwnerInboxTab::Done => self
                .decided()
                .iter()
                .map(|d| d.item.request_id.clone())
                .collect(),
        }
    }

    /// Moves the selection one row down or up the list shown.
    pub fn step(&mut self, offset: isize) {
        let ids = self.ids();
        if ids.is_empty() {
            return;
        }
        let index = self
            .selected()
            .and_then(|id| ids.iter().position(|other| *other == id))
            .unwrap_or(0) as isize;
        let next = (index + offset).clamp(0, ids.len() as isize - 1) as usize;
        self.open = Some(ids[next].clone());
    }

    /// Holds a decision for the Undo window and selects the next request,
    /// or the previous one after the last. `None` while another is held (the
    /// controller sends that one first), while this one is sending, or when
    /// the request is not listed.
    pub fn hold(
        &mut self,
        request_id: &str,
        outcome: OwnerInboxOutcomeWord,
        answer: Option<String>,
    ) -> Option<OwnerInboxHeld> {
        if self.held.is_some() || self.sending.as_deref() == Some(request_id) {
            return None;
        }
        let item = self.item(request_id)?.clone();
        let ids: Vec<String> = self.shown().iter().map(|i| i.request_id.clone()).collect();
        let index = ids.iter().position(|id| id == request_id);
        self.holds += 1;
        let held = OwnerInboxHeld {
            item,
            outcome,
            answer,
            choice_ids: Vec::new(),
            token: self.holds,
        };
        self.held = Some(held.clone());
        self.notice = None;
        if let Some(index) = index {
            let rest: Vec<&String> = ids.iter().filter(|id| *id != request_id).collect();
            self.open = (!rest.is_empty()).then(|| rest[index.min(rest.len() - 1)].clone());
        }
        Some(held)
    }

    /// Takes back the held decision; its request is listed and selected
    /// again.
    pub fn undo(&mut self) -> Option<OwnerInboxHeld> {
        let held = self.held.take()?;
        self.tab = OwnerInboxTab::Waiting;
        self.open = Some(held.item.request_id.clone());
        Some(held)
    }

    /// The held decision leaves the hold to be sent.
    pub fn release(&mut self, token: u64) -> Option<OwnerInboxHeld> {
        if self.held.as_ref().is_some_and(|held| held.token == token) {
            self.held.take()
        } else {
            None
        }
    }

    /// A sent decision goes to Done.
    pub fn record(&mut self, held: OwnerInboxHeld, at: DateTime<Utc>) {
        self.settle(&held.item.request_id);
        self.done.insert(
            0,
            OwnerInboxDone {
                item: held.item,
                outcome: held.outcome,
                answer: held.answer,
                at,
            },
        );
    }

    /// Every listed request, as the core sorted them.
    pub fn items(&self) -> &[OwnerInboxItem] {
        &self.items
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
        self.tab = OwnerInboxTab::Waiting;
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

    /// The choices ticked on the open question; none once another opens.
    pub fn picked(&self) -> &[String] {
        if self.picked_for.is_some() && self.picked_for == self.open {
            &self.picked
        } else {
            &[]
        }
    }

    /// Holds an answer of picked choices for the Undo window, shown as
    /// their labels.
    pub fn hold_choices(
        &mut self,
        request_id: &str,
        choice_ids: Vec<String>,
    ) -> Option<OwnerInboxHeld> {
        let item = self.item(request_id)?;
        let labels: Vec<String> = choice_ids
            .iter()
            .filter_map(|id| item.choices.iter().find(|choice| &choice.id == id))
            .map(|choice| choice.label.clone())
            .collect();
        let mut held =
            self.hold(request_id, OwnerInboxOutcomeWord::Answered, Some(labels.join(", ")))?;
        held.choice_ids = choice_ids;
        self.held = Some(held.clone());
        Some(held)
    }

    /// Ticks or unticks one of the open question's choices.
    pub fn toggle_choice(&mut self, choice_id: &str) {
        if self.picked_for != self.open {
            self.picked.clear();
            self.picked_for = self.open.clone();
        }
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

/// "now", "4m", "1h", "2d" since it was asked.
pub fn owner_inbox_ago(item: &OwnerInboxItem, now: DateTime<Utc>) -> String {
    let Ok(at) = DateTime::parse_from_rfc3339(&item.created_at) else {
        return String::new();
    };
    let seconds = (now - at.with_timezone(&Utc)).num_seconds().max(0);
    match seconds {
        ..60 => "now".into(),
        ..3600 => format!("{}m", seconds / 60),
        ..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// Whole minutes until it expires, at least 1; `None` without an expiry.
pub fn owner_inbox_minutes_until(item: &OwnerInboxItem, now: DateTime<Utc>) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(item.expires_at.as_deref()?).ok()?;
    let seconds = (at.with_timezone(&Utc) - now).num_seconds();
    Some(((seconds + 59).div_euclid(60)).max(1))
}

/// The expiry as "HH:MM" in `zone`.
pub fn owner_inbox_expires_clock<Tz: chrono::TimeZone>(item: &OwnerInboxItem, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let at = DateTime::parse_from_rfc3339(item.expires_at.as_deref()?).ok()?;
    Some(at.with_timezone(zone).format("%H:%M").to_string())
}

/// A time as "HH:MM" in `zone`.
pub fn owner_inbox_clock<Tz: chrono::TimeZone>(at: DateTime<Utc>, zone: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(zone).format("%H:%M").to_string()
}

/// The request as the core sent it, for Raw request.
pub fn owner_inbox_raw(item: &OwnerInboxItem) -> String {
    serde_json::to_string_pretty(item).unwrap_or_default()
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
