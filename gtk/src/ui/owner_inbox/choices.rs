//! Answering a question with its ready choices: one tap, or ticks and
//! Submit, each after the Undo window like a typed answer. The Mac's
//! `answerChoice`, `submitChoices` and `toggleChoice` in `OwnerInboxModel`.

use super::super::app::App;
use crate::models::{owner_inbox_answer_ok, owner_inbox_expired};
use agent_relay_desktop_core::contract::owner_inbox::OwnerInboxKind;

impl App {
    /// Sends the choices ticked on the open multi-select question, after
    /// the Undo window, with the words typed beside them when it allows
    /// another answer.
    pub fn submit_owner_inbox_choices(&self, id: &str) {
        let (picked, other_ok) = self.with_state(|state| {
            let data = &state.owner_inbox;
            let picked = if data.open.as_deref() == Some(id) {
                data.picked().to_vec()
            } else {
                Vec::new()
            };
            (picked, data.item(id).is_some_and(|item| item.allow_other))
        });
        let shell = self.shell();
        let other = shell
            .as_ref()
            .filter(|shell| other_ok && shell.owner_inbox.answer_for.borrow().as_deref() == Some(id))
            .map(|shell| shell.owner_inbox.answer_text())
            .filter(|text| owner_inbox_answer_ok(text))
            .map(|text| text.trim().to_string());
        if self.hold_owner_inbox_choices(id, picked, other.clone()) && other.is_some() {
            if let Some(shell) = shell {
                shell.owner_inbox.set_answer_text("");
            }
        }
    }

    /// Answers a question with one of its choices, in one tap, after the
    /// Undo window like a typed answer.
    pub fn answer_owner_inbox_choice(&self, id: &str, choice_id: &str) {
        self.hold_owner_inbox_choices(id, vec![choice_id.to_string()], None);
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

    /// Ticks or unticks a choice of the open multi-select question.
    pub(super) fn toggle_owner_inbox_choice(&self, id: &str, choice_id: &str) {
        self.update_state(|state| state.owner_inbox.toggle_choice(id, choice_id));
        self.render_owner_inbox();
    }
}
