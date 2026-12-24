//! How a question with ready answers is answered: Yes and No, a button
//! per choice, tick boxes, or words; and where the question was asked.
//! The Mac's `OwnerInbox.answerStyle`, `sourceLine` and `choiceNote` match.

use super::{
    owner_inbox_answer_ok, OwnerInboxData, OwnerInboxHeld, OwnerInboxOutcomeWord,
    OWNER_INBOX_MAX_ANSWER, OWNER_INBOX_REPORTED, OWNER_INBOX_SESSION,
};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxChoice, OwnerInboxItem, OwnerInboxKind,
};

/// How a question is answered in the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerInboxAnswerStyle<'a> {
    /// In words only, as before choices.
    Text,
    /// Not from this app: its choices could not be read. The card says so.
    Unreadable,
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

/// Stands in for the answer controls when the choices could not be read;
/// desktop-core refuses an answer with the same words.
pub const OWNER_INBOX_CHOICES_UNREADABLE: &str =
    agent_relay_desktop_core::owner_inbox::CHOICES_UNREADABLE;

/// The choice-id pairs that read as yes and no. Only ids decide: a label
/// is the agent's free text.
const YES_NO_IDS: [(&str, &str); 3] = [("yes", "no"), ("approve", "deny"), ("allow", "deny")];

/// How `item` is answered: its choices decide, and a question without
/// any is answered in words. `allow_other` adds the text field to any of
/// them. The Mac's `OwnerInbox.answerStyle` matches.
pub fn owner_inbox_answer_style(item: &OwnerInboxItem) -> OwnerInboxAnswerStyle<'_> {
    if item.kind == OwnerInboxKind::Question && item.choices_unreadable {
        return OwnerInboxAnswerStyle::Unreadable;
    }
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

/// Where the agent says the question was asked: "Agent reports: Codex ·
/// session 019b2f4e… · Bash · relay-app". `None` when the site said nothing. The Mac's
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
    (!parts.is_empty()).then(|| format!("{OWNER_INBOX_REPORTED} {}", parts.join(" · ")))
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

/// Whether `item` has an answer field: a question without choices, or one
/// whose choices allow another answer. Return starts it. The Mac's
/// `OwnerInbox.takesWords` matches.
pub fn owner_inbox_takes_words(item: &OwnerInboxItem) -> bool {
    item.kind == OwnerInboxKind::Question
        && (owner_inbox_answer_style(item) == OwnerInboxAnswerStyle::Text || item.allow_other)
}

/// What shows under a choice titled `title`: the agent's own label when the
/// title is Yes or No and says otherwise, then its description. `None` when
/// there is neither. The Mac's `OwnerInbox.choiceNote` matches.
pub fn owner_inbox_choice_note(choice: &OwnerInboxChoice, title: &str) -> Option<String> {
    let mut parts = Vec::new();
    let label = choice.label.trim();
    if !label.is_empty() && label.to_lowercase() != title.to_lowercase() {
        parts.push(label.to_string());
    }
    if let Some(description) = choice.description.as_deref().map(str::trim) {
        if !description.is_empty() {
            parts.push(description.to_string());
        }
    }
    (!parts.is_empty()).then(|| parts.join(" \u{2014} "))
}

/// What is typed is not an answer the core takes (too long).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerInboxWordsRefused;

impl std::fmt::Display for OwnerInboxWordsRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "An answer is 1 to {OWNER_INBOX_MAX_ANSWER} characters.")
    }
}

impl std::error::Error for OwnerInboxWordsRefused {}

/// The words to send beside `item`'s ticks: `Ok(None)` when it takes none or
/// nothing is typed, `Err` when what is typed cannot be sent, so it is never
/// left out unsaid. The Mac's `OwnerInbox.wordsBesideOK` matches.
pub fn owner_inbox_words_beside(item: &OwnerInboxItem, typed: &str) -> Result<Option<String>, OwnerInboxWordsRefused> {
    let words = typed.trim();
    if !(item.multi_select && item.allow_other) || words.is_empty() {
        Ok(None)
    } else if owner_inbox_answer_ok(words) {
        Ok(Some(words.to_string()))
    } else {
        Err(OwnerInboxWordsRefused)
    }
}

impl OwnerInboxHeld {
    /// The words typed for this answer: the answer itself when no choice was
    /// picked, otherwise only what was typed beside the choices. The Mac's
    /// `OwnerInboxHeld.typed`.
    pub fn typed(&self) -> Option<&str> {
        if self.choice_ids.is_empty() {
            self.answer.as_deref()
        } else {
            self.other.as_deref()
        }
    }
}

impl OwnerInboxData {
    /// The item opened in place; the detail shows `selected()`.
    pub fn open(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// Opens a request, or none. Opening another clears the ticks, as the
    /// Mac's `OwnerInboxList.open` does.
    pub fn set_open(&mut self, open: Option<String>) {
        if self.open == open {
            return;
        }
        // Only boxes on screen need drawing again. Behind a search the ticks
        // are another question's, and a redraw would take the scroll position
        // and the focus from the question shown.
        let on_screen = self.open.is_some() && self.selected() == self.open;
        self.open = open;
        if !self.picked.is_empty() {
            self.picked.clear();
            if on_screen {
                self.ticks_cleared += 1;
            }
        }
    }

    /// The choices ticked on `request_id`; none unless it is the one open.
    pub fn picked_on(&self, request_id: &str) -> &[String] {
        if self.open() == Some(request_id) {
            &self.picked
        } else {
            &[]
        }
    }

    /// Whether Submit can send `request_id`'s ticks, with `typed` in its
    /// field: something is ticked, and the words can be sent or there are none.
    pub fn can_submit(&self, request_id: &str, typed: &str) -> bool {
        !self.picked_on(request_id).is_empty()
            && self
                .item(request_id)
                .is_some_and(|item| owner_inbox_words_beside(item, typed).is_ok())
    }

    /// What the page is drawn from. Ticks are left out (`ticks_cleared` still
    /// draws the boxes again when they are cleared), and the request
    /// shown stands for the one opened: ticking updates its own controls, and
    /// a redraw would lose the scroll position and the focus.
    pub fn drawn_from(&self) -> OwnerInboxData {
        OwnerInboxData {
            open: self.selected(),
            picked: Vec::new(),
            ..self.clone()
        }
    }

    /// Holds an answer of picked choices for the Undo window, shown as
    /// their labels then any words typed beside them, as the site records
    /// it. Only ids the question offers are held, and words only on a
    /// multi-select question that allows another answer; `None` otherwise.
    pub fn hold_choices(
        &mut self,
        request_id: &str,
        choice_ids: Vec<String>,
        other: Option<String>,
    ) -> Option<OwnerInboxHeld> {
        let item = self.item(request_id)?;
        let mut shown: Vec<String> = item
            .choices
            .iter()
            .filter(|choice| choice_ids.contains(&choice.id))
            .map(|choice| choice.label.clone())
            .collect();
        if shown.is_empty() || shown.len() != choice_ids.len() {
            return None;
        }
        if other.is_some() && !(item.multi_select && item.allow_other) {
            return None;
        }
        shown.extend(other.clone());
        let mut held =
            self.hold(request_id, OwnerInboxOutcomeWord::Answered, Some(shown.join(", ")))?;
        held.choice_ids = choice_ids;
        held.other = other;
        self.held = Some(held.clone());
        Some(held)
    }

    /// Ticks or unticks one of the shown question's choices. The detail can
    /// show the first row before any row is opened: a tick opens it, so the
    /// ticks and Submit belong to the question they were made on.
    pub fn toggle_choice(&mut self, request_id: &str, choice_id: &str) {
        self.set_open(Some(request_id.to_string()));
        if let Some(at) = self.picked.iter().position(|id| id == choice_id) {
            self.picked.remove(at);
        } else {
            self.picked.push(choice_id.to_string());
        }
    }
}
