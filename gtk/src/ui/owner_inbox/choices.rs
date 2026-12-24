//! Answering a question with its ready choices: one tap, or ticks and
//! Submit, each after the Undo window like a typed answer. The Mac's
//! `answerChoice`, `submitChoices` and `toggleChoice` in `OwnerInboxModel`.

use super::super::app::App;
use crate::models::{owner_inbox_answer_ok, owner_inbox_expired, owner_inbox_words_beside};
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxItem, OwnerInboxKind};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Sends the choices ticked on the multi-select question shown, after
    /// the Undo window, with the words typed beside them when it allows
    /// another answer. Words that cannot be sent hold everything back.
    pub fn submit_owner_inbox_choices(&self, id: &str) {
        let typed = self.owner_inbox_typed(id);
        let (picked, words) = self.with_state(|state| {
            let data = &state.owner_inbox;
            let words = data.item(id).map(|item| owner_inbox_words_beside(item, &typed));
            (data.picked_on(id).to_vec(), words)
        });
        let Some(Ok(other)) = words else {
            return;
        };
        if self.hold_owner_inbox_choices(id, picked, other.clone()) && other.is_some() {
            if let Some(shell) = self.shell() {
                shell.owner_inbox.set_answer_text("");
            }
        }
    }

    /// What is typed for `id`; empty while the field is another request's.
    fn owner_inbox_typed(&self, id: &str) -> String {
        self.shell()
            .filter(|shell| shell.owner_inbox.answer_for.borrow().as_deref() == Some(id))
            .map(|shell| shell.owner_inbox.answer_text())
            .unwrap_or_default()
    }

    /// The answer controls follow what is typed and ticked, without a redraw.
    pub(super) fn update_owner_inbox_controls(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let controls = shell.owner_inbox.controls.borrow().clone();
        let id = controls.request_id.as_str();
        let typed = self.owner_inbox_typed(id);
        let (busy, submit, choice_draft) = self.with_state(|state| {
            let data = &state.owner_inbox;
            (
                data.sending.as_deref() == Some(id),
                data.can_submit(id, &typed),
                data.item(id).is_some_and(|item| has_choice_draft(item, &typed)),
            )
        });
        if let Some(button) = &controls.send {
            button.set_sensitive(!busy && owner_inbox_answer_ok(&typed));
        }
        if let Some(button) = &controls.submit {
            button.set_sensitive(!busy && submit);
        }
        for button in &controls.choices {
            button.set_sensitive(!busy && !choice_draft);
        }
        if let Some(hint) = &controls.choice_draft_hint {
            hint.set_visible(choice_draft);
        }
    }

    /// Answers a question with one of its choices, in one tap, after the
    /// Undo window like a typed answer.
    pub fn answer_owner_inbox_choice(&self, id: &str, choice_id: &str) {
        let typed = self.owner_inbox_typed(id);
        let choice_draft = self.with_state(|state| {
            state.owner_inbox.item(id).is_some_and(|item| has_choice_draft(item, &typed))
        });
        if !choice_draft {
            self.hold_owner_inbox_choices(id, vec![choice_id.to_string()], None);
        }
    }

    /// True when the choices are held for the Undo window.
    pub(super) fn hold_owner_inbox_choices(&self, id: &str, choice_ids: Vec<String>, other: Option<String>) -> bool {
        let now = chrono::Utc::now();
        let ok = !choice_ids.is_empty()
            && self.with_state(|state| {
                state.owner_inbox.item(id).is_some_and(|item| {
                    item.kind == OwnerInboxKind::Question && !owner_inbox_expired(item, now)
                })
            });
        if !ok {
            return false;
        }
        self.send_held_owner_inbox_now();
        let Some(held) =
            self.update_state(|state| state.owner_inbox.hold_choices(id, choice_ids, other))
        else {
            return false;
        };
        self.schedule_owner_inbox(held);
        true
    }

    /// Ticks or unticks a choice of the multi-select question shown.
    pub(super) fn toggle_owner_inbox_choice(&self, id: &str, choice_id: &str) {
        self.update_state(|state| state.owner_inbox.toggle_choice(id, choice_id));
        self.update_owner_inbox_controls();
    }
}

/// A one-tap choice would replace this question's typed answer.
fn has_choice_draft(item: &OwnerInboxItem, typed: &str) -> bool {
    item.allow_other && !item.multi_select && !item.choices.is_empty() && !typed.trim().is_empty()
}
