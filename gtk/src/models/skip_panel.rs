//! The Skip panel's words, layouts and page descriptions (desktop-core's
//! `skip_panel.*`). Skip summarizes the page the person is looking at and
//! answers questions about it. The Mac's `SkipPanelCopy` and
//! `SkipPageDescriber` (`SkipPanelModel.swift`) match them word for word.

use super::LocalSessionRow;
use agent_relay_desktop_core::contract::skip_panel::{SkipAppAction, SkipAppActionKind, SkipTurn};
use agent_relay_node::relay::contract::transcript::LocalTranscriptEntry;

/// A Suggestions row on Home: its icon, what it says and what it asks
/// Skip. The Mac's `HomeQuestion`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeQuestion {
    pub icon: &'static str,
    pub label: String,
    pub prompt: String,
    /// Sends the other machines' agent counts with the question.
    pub other_machines: bool,
}

impl HomeQuestion {
    fn new(icon: &'static str, label: &str) -> HomeQuestion {
        HomeQuestion {
            icon,
            label: label.into(),
            prompt: label.into(),
            other_machines: false,
        }
    }
}

/// Before anything is asked, what Skip can answer from this computer's
/// sessions, tasks and machines (spend isn't offered: Skip is given no cost
/// data); afterwards, Skip's own follow-ups.
pub fn home_questions(empty: bool, follow_ups: &[String]) -> Vec<HomeQuestion> {
    let prompts = super::HOME_SUGGESTIONS;
    if empty {
        return vec![
            HomeQuestion::new("emblem-ok-symbolic", prompts[0]),
            HomeQuestion::new("view-list-bullet-symbolic", prompts[1]),
            HomeQuestion::new("dialog-warning-symbolic", prompts[2]),
            HomeQuestion::new("media-playlist-shuffle-symbolic", prompts[3]),
            HomeQuestion {
                prompt: super::HOME_OTHER_MACHINES_PROMPT.into(),
                other_machines: true,
                ..HomeQuestion::new("computer-symbolic", super::HOME_OTHER_MACHINES)
            },
        ];
    }
    let next: Vec<&str> = if follow_ups.is_empty() {
        vec![prompts[4], prompts[2]]
    } else {
        follow_ups.iter().take(3).map(String::as_str).collect()
    };
    next.into_iter()
        .map(|q| HomeQuestion::new("mail-reply-sender-symbolic", q))
        .collect()
}

pub const SKIP_TITLE: &str = "Orchestrator";
pub const SKIP_SETTING_TITLE: &str = "Orchestrator panel (preview)";
pub const SKIP_SETTING_DETAIL: &str = "Ask about the context you choose using Claude or Codex signed in on this computer. Conversations stay in this window and use your local provider account.";
pub const SKIP_ENVIRONMENT_ON: &str = "Turned on by AGENT_RELAY_SKIP_CHAT.";
pub const SKIP_ENVIRONMENT_OFF: &str = "Turned off by AGENT_RELAY_SKIP_CHAT.";
pub const SKIP_COLLAPSE: &str = "Collapse the Orchestrator";
pub const SKIP_EXPAND: &str = "Open the Orchestrator";
pub const SKIP_FULL_WINDOW: &str = "Fill the window";
pub const SKIP_EXIT_FULL_WINDOW: &str = "Back beside the page";
pub const SKIP_REFRESH: &str = "Summarize this page again";
/// The call button; GTK has no voice connection, so it shows the core's
/// reason instead (`skip_panel.voice_state`). The Mac's `SkipVoiceCopy`.
pub const SKIP_CALL: &str = "Call the Orchestrator";
pub const SKIP_PLACEHOLDER: &str = "Ask the Orchestrator about this page";
pub const SKIP_SEND: &str = "Ask";
pub const SKIP_ON_THIS_PAGE: &str = "On this page";
pub const SKIP_READING: &str = "The Orchestrator is reading this page…";
pub const SKIP_THINKING: &str = "The Orchestrator is thinking…";
pub const ORCHESTRATOR_THINKING: &str = "Thinking";

/// A duration as the design writes it: 4s, 1m 05s, 1h 02m, 2d 3h.
pub fn orchestrator_duration(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    if total < 60 {
        return format!("{total}s");
    }
    let minutes = total / 60;
    if minutes < 60 {
        return format!("{minutes}m {:02}s", total % 60);
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h {:02}m", minutes % 60);
    }
    format!("{}d {}h", hours / 24, hours % 24)
}

pub fn orchestrator_worked_for(ms: i64) -> String {
    format!("Worked for {}", orchestrator_duration(ms))
}
pub const SKIP_NO_PAGE: &str = "Open a page and the Orchestrator will summarize it here.";
pub const SKIP_YOU: &str = "You";
pub const SKIP_SUGGESTIONS_TITLE: &str = "Ask next";
pub const SKIP_ACTIONS_TITLE: &str = "The Orchestrator can open";
pub const SKIP_NOT_FOUND: &str = "The Orchestrator could not find that session here.";
pub const SKIP_ABOUT: &str = "About the Orchestrator";
pub const SKIP_ABOUT_TITLE: &str = "Meet the Orchestrator";
pub const SKIP_ABOUT_BODY: &str = "Your local assistant, powered by Claude or Codex on this computer. It answers questions about the context you choose.";
pub const SKIP_ABILITIES_TITLE: &str = "What the Orchestrator can do";
pub const SKIP_EXAMPLES_TITLE: &str = "Try asking";

/// Read-only help from the context the person chooses.
pub const SKIP_ABILITIES: [(&str, &str, &str); 3] = [
    (
        "edit-find-symbolic",
        "Summarize context",
        "What's here, what needs you, what's stuck.",
    ),
    (
        "go-jump-symbolic",
        "Find your way around",
        "Opens sessions, searches, and opens Settings for you.",
    ),
    (
        "utilities-system-monitor-symbolic",
        "Understand your sessions",
        "Answers from the session and task context you choose.",
    ),
];

pub const SKIP_EXAMPLES: [&str; 3] = [
    "What needs my attention here?",
    "Is anything on this page stuck?",
    "What should I do next?",
];

/// How the panel sits in the window: a narrow rail, a column beside the
/// page, or the whole window. The Mac's `SkipPanelLayout` has the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkipPanelLayout {
    Collapsed,
    #[default]
    Expanded,
    FullWindow,
}

impl SkipPanelLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            SkipPanelLayout::Collapsed => "collapsed",
            SkipPanelLayout::Expanded => "expanded",
            SkipPanelLayout::FullWindow => "full_window",
        }
    }

    pub fn from_name(name: &str) -> Option<SkipPanelLayout> {
        match name {
            "collapsed" => Some(SkipPanelLayout::Collapsed),
            "expanded" => Some(SkipPanelLayout::Expanded),
            "full_window" => Some(SkipPanelLayout::FullWindow),
            _ => None,
        }
    }
}

/// What a button for `action` says when Skip gave no words. `pane_title`
/// names a Settings pane by its `pane` value.
pub fn skip_action_label(
    action: &SkipAppAction,
    pane_title: impl Fn(&str) -> Option<&'static str>,
) -> String {
    if let Some(label) = action.label.as_deref().filter(|label| !label.is_empty()) {
        return label.to_string();
    }
    match action.kind {
        SkipAppActionKind::OpenSessions => "Open sessions".into(),
        SkipAppActionKind::OpenSession => "Open the session".into(),
        SkipAppActionKind::SearchSessions => format!(
            "Search sessions for “{}”",
            action.query.as_deref().unwrap_or_default()
        ),
        SkipAppActionKind::OpenSettings => format!(
            "Open Settings › {}",
            action
                .pane
                .as_deref()
                .and_then(pane_title)
                .unwrap_or_default()
        ),
        SkipAppActionKind::SessionDetails => if action.show == Some(false) {
            "Hide session details"
        } else {
            "Show session details"
        }
        .into(),
        SkipAppActionKind::Panel => match action.layout.as_deref() {
            Some("collapsed") => "Collapse the Orchestrator",
            Some("full_window") => "Fill the window with the Orchestrator",
            _ => "Show the Orchestrator beside the page",
        }
        .into(),
    }
}

/// The line left in the conversation after Skip did something.
pub fn skip_action_done(label: &str) -> String {
    format!("Orchestrator: {label}")
}

/// A Skip reply as text: a trailing `SKIP_APP_TASK` line is task-card data,
/// not words to show.
pub fn skip_visible_text(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    if lines
        .last()
        .is_some_and(|line| line.starts_with("SKIP_APP_TASK "))
    {
        lines.pop();
    }
    lines.join("\n")
}

/// What the window shows, described for Skip. `key` names the page (a
/// different key is a different conversation); `text` is what is on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkipPageSnapshot {
    pub key: String,
    pub title: String,
    pub text: String,
    /// What the page shows without the clock: the sessions list's "updated
    /// 5m ago" ages as absolute times. A summary is asked again only when
    /// this changes, not as time passes on an idle page.
    pub basis: String,
}

impl SkipPageSnapshot {
    /// A page whose text has no clock in it: its basis is its text.
    pub fn new(key: String, title: String, text: String) -> SkipPageSnapshot {
        SkipPageSnapshot {
            key,
            title,
            basis: text.clone(),
            text,
        }
    }
}

/// One page's conversation: Skip's summary, then questions and answers.
#[derive(Clone, Debug, Default)]
pub struct SkipPageThread {
    pub text: String,
    /// The page's [`SkipPageSnapshot::basis`] when it was summarized.
    pub basis: String,
    pub summary: Option<String>,
    /// When the summary arrived, in milliseconds since the epoch.
    pub summarized_at_ms: Option<i64>,
    pub turns: Vec<SkipTurn>,
    pub suggestions: Vec<String>,
    /// What Skip offers to open, from a summary: the person clicks.
    pub actions: Vec<SkipAppAction>,
    /// What Skip did in the app, under its answers.
    pub done: Vec<String>,
    pub asking: bool,
    /// When the question being answered was asked, and how long the last
    /// answer took, in milliseconds: "Thinking 3s", then "Worked for 4s".
    pub asked_at_ms: Option<i64>,
    pub worked_for_ms: Option<i64>,
    /// The sessions Skip's `[S3]` citations name in this conversation, by
    /// handle; a session keeps its handle for the whole conversation.
    pub references: std::collections::BTreeMap<
        String,
        agent_relay_desktop_core::contract::skip_panel::SkipEvidenceReference,
    >,
    pub error: Option<String>,
    /// First summaries that failed in a row, and when the last one did:
    /// a failed first summary is tried again on a backoff.
    pub failures: u32,
    pub failed_at_ms: Option<i64>,
}

impl SkipPageThread {
    pub fn new(text: &str) -> SkipPageThread {
        SkipPageThread {
            text: text.to_string(),
            basis: text.to_string(),
            ..SkipPageThread::default()
        }
    }

    /// Skip's own suggestions, else the stock questions under a summary
    /// nobody has asked about yet.
    pub fn shown_suggestions(&self) -> Vec<String> {
        if self.summary.is_none() {
            return Vec::new();
        }
        if !self.suggestions.is_empty() {
            return self.suggestions.clone();
        }
        if self.turns.is_empty() {
            return SKIP_EXAMPLES.iter().map(|s| s.to_string()).collect();
        }
        Vec::new()
    }
}

/// A page's summary is asked for after it rests this long, so passing
/// through pages asks nothing.
pub const SKIP_SETTLE_MS: u64 = 1_200;
/// A page whose contents changed is summarized again after this long.
pub const SKIP_STALE_AFTER_MS: i64 = 5 * 60 * 1_000;

/// A failed first summary is tried again after this long, doubling with
/// each failure in a row up to [`SKIP_STALE_AFTER_MS`].
pub const SKIP_RETRY_FIRST_MS: i64 = 30 * 1_000;

/// How long after `failures` failed first summaries in a row the next try
/// waits.
pub fn skip_retry_after_ms(failures: u32) -> i64 {
    let doublings = failures.saturating_sub(1).min(8);
    (SKIP_RETRY_FIRST_MS << doublings).min(SKIP_STALE_AFTER_MS)
}

/// Whether `page` needs a summary now, given its conversation so far.
pub fn skip_needs_summary(
    thread: Option<&SkipPageThread>,
    page: &SkipPageSnapshot,
    now_ms: i64,
) -> bool {
    let Some(thread) = thread else {
        return true;
    };
    if thread.asking {
        return false;
    }
    // Time passing alone is no change: only what the page shows counts.
    let changed = thread.basis != page.basis;
    if thread.summary.is_none() {
        return match (&thread.error, thread.failed_at_ms) {
            (None, _) => true,
            // A failed first summary is tried again when the page changes,
            // or once its backoff has passed.
            (Some(_), Some(at)) => changed || now_ms - at >= skip_retry_after_ms(thread.failures),
            (Some(_), None) => changed,
        };
    }
    let stale = thread
        .summarized_at_ms
        .is_some_and(|at| now_ms - at > SKIP_STALE_AFTER_MS);
    stale && changed
}

pub const SKIP_SESSION_ROWS: usize = 60;
pub const SKIP_TRANSCRIPT_LINES: usize = 40;
const LINE_CHARS: usize = 600;

/// The sessions list, as Skip is told about it.
pub fn skip_sessions_page(rows: &[LocalSessionRow], search: &str, now_ms: i64) -> SkipPageSnapshot {
    let query = search.trim();
    let matching = if query.is_empty() {
        String::new()
    } else {
        format!(" matching “{query}”")
    };
    let mut lines = vec![format!(
        "Sessions on this computer{matching}: {} listed.",
        rows.len()
    )];
    let mut basis = lines.clone();
    for row in rows.iter().take(SKIP_SESSION_ROWS) {
        let mut facts = vec![row.source().to_string()];
        if let Some(project) = row_project(row) {
            facts.push(format!("project {project}"));
        }
        if let Some(relay) = &row.relay {
            facts.push(
                if relay.live {
                    "running, on the relay"
                } else {
                    "not running"
                }
                .into(),
            );
        }
        let mut stable = facts.clone();
        if let Some(updated) = row_updated_ms(row) {
            facts.push(format!("updated {}", relative(updated, now_ms)));
            stable.push(format!("updated at {updated}"));
        }
        let row_line = |facts: &[String]| {
            format!(
                "- {} ({}) [id: {}]",
                clip(&row.title()),
                facts.join(", "),
                row.key()
            )
        };
        lines.push(row_line(&facts));
        basis.push(row_line(&stable));
    }
    if rows.len() > SKIP_SESSION_ROWS {
        let more = format!("…and {} more.", rows.len() - SKIP_SESSION_ROWS);
        lines.push(more.clone());
        basis.push(more);
    }
    SkipPageSnapshot {
        key: format!("sessions|{query}"),
        title: "Sessions".into(),
        text: lines.join("\n"),
        basis: basis.join("\n"),
    }
}

/// One session's conversation, as Skip is told about it: who it is and
/// the latest lines shown.
pub fn skip_session_page(
    row: &LocalSessionRow,
    entries: &[LocalTranscriptEntry],
) -> SkipPageSnapshot {
    let title = row.title();
    let mut lines = vec![
        format!("Session: {} [id: {}]", clip(&title), row.key()),
        format!("Harness: {}", row.source()),
    ];
    if let Some(project) = row_project(row) {
        lines.push(format!("Project: {project}"));
    }
    if let Some(relay) = &row.relay {
        lines.push(
            if relay.live {
                "Status: running, on the relay"
            } else {
                "Status: not running"
            }
            .into(),
        );
    }
    append_entries(&mut lines, entries);
    SkipPageSnapshot::new(format!("session|{}", row.key()), title, lines.join("\n"))
}

/// A conversation with an agent on another computer.
pub fn skip_agent_page(
    key: &str,
    name: &str,
    meta: &str,
    entries: &[LocalTranscriptEntry],
) -> SkipPageSnapshot {
    let mut lines = vec![format!("Conversation with {} [id: {key}]", clip(name))];
    if !meta.is_empty() {
        lines.push(format!("About: {}", clip(meta)));
    }
    append_entries(&mut lines, entries);
    SkipPageSnapshot::new(format!("agent|{key}"), name.to_string(), lines.join("\n"))
}

/// A page with nothing to list but its name and purpose: a Settings pane,
/// Messages, or Chat with nobody chosen.
pub fn skip_plain_page(key: &str, title: &str, detail: &str) -> SkipPageSnapshot {
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(": {detail}")
    };
    SkipPageSnapshot::new(
        key.to_string(),
        title.to_string(),
        format!("{title}{detail}"),
    )
}

/// A Settings pane, keyed by its `pane` value.
pub fn skip_settings_page(pane: &str, title: &str, subtitle: &str) -> SkipPageSnapshot {
    skip_plain_page(
        &format!("settings|{pane}"),
        &format!("Settings › {title}"),
        subtitle,
    )
}

fn append_entries(lines: &mut Vec<String>, entries: &[LocalTranscriptEntry]) {
    let shown: Vec<&LocalTranscriptEntry> = entries
        .iter()
        .filter(|entry| {
            matches!(entry.kind.as_str(), "text" | "tool_use") && !entry.text.is_empty()
        })
        .collect();
    if shown.is_empty() {
        lines.extend([String::new(), "No transcript lines are shown yet.".into()]);
        return;
    }
    lines.extend([String::new(), "Latest transcript lines:".into()]);
    let skip = shown.len().saturating_sub(SKIP_TRANSCRIPT_LINES);
    for entry in &shown[skip..] {
        let who = if entry.kind == "tool_use" {
            "tool"
        } else {
            entry.role.as_str()
        };
        lines.push(format!("[{who}] {}", clip(&entry.text)));
    }
}

fn row_project(row: &LocalSessionRow) -> Option<String> {
    row.relay
        .as_ref()
        .and_then(|relay| relay.project.clone())
        .or_else(|| {
            row.upload
                .as_ref()
                .and_then(|upload| upload.project.clone())
        })
        .filter(|project| !project.trim().is_empty())
}

fn row_updated_ms(row: &LocalSessionRow) -> Option<i64> {
    let relay = row.relay.as_ref().and_then(|relay| relay.updated_at_ms);
    let upload = row
        .upload
        .as_ref()
        .and_then(|upload| upload.last_activity_ms);
    relay.max(upload)
}

fn clip(text: &str) -> String {
    let flat = text.replace('\n', " ");
    if flat.chars().count() <= LINE_CHARS {
        flat
    } else {
        format!("{}…", flat.chars().take(LINE_CHARS).collect::<String>())
    }
}

fn relative(at_ms: i64, now_ms: i64) -> String {
    let minutes = (now_ms - at_ms) / 60_000;
    if minutes < 1 {
        "just now".into()
    } else if minutes < 60 {
        format!("{minutes}m ago")
    } else if minutes < 24 * 60 {
        format!("{}h ago", minutes / 60)
    } else {
        format!("{}d ago", minutes / (24 * 60))
    }
}

mod data;
pub use data::*;
mod evidence;
pub use evidence::*;

#[cfg(test)]
mod tests;
