//! The Inbox (`Page::OwnerInbox`; desktop design Part B §1): the questions
//! and approval requests the person's own agents are waiting on, read from
//! desktop-core's `owner_inbox.*`. The list sits beside the selected
//! request; a question takes an answer, an approval request Approve or
//! Deny, and a decision waits five seconds for Undo before it is sent.
//! A notification's link (`OWNER_INBOX_LINK` and the item's id) opens its
//! item here, on Linux through `app.open-owner-inbox` and on Windows through
//! the activation's `open-link`. The Mac's `OwnerInboxPage`
//! (`OwnerInboxView.swift`) is the reference.
//!
//! What an item says, and what the person answers, stay in this window:
//! nothing here logs them.

use super::app::App;
use super::state::Page;
use crate::bridge::CoreError;
use crate::models::{
    owner_inbox_answer_ok, owner_inbox_expired, owner_inbox_link_item,
    owner_inbox_still_as_shown, OwnerInboxHeld, OwnerInboxOutcome,
    OwnerInboxOutcomeWord, OwnerInboxTab, OWNER_INBOX_CHANGED, OWNER_INBOX_EXPIRED,
    OWNER_INBOX_UNDO_WINDOW,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxAnswerParams, OwnerInboxDecideParams, OwnerInboxDecision, OwnerInboxKind,
    OwnerInboxState,
};
use agent_relay_node::relay::contract::NoParams;
use agent_relay_node::relay::protocol::ErrorKind;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

mod choices;
mod view;

/// The selected question's answer controls, as last drawn.
#[derive(Clone, Default)]
struct OwnerInboxControls {
    request_id: String,
    send: Option<gtk::Button>,
    submit: Option<gtk::Button>,
    choices: Vec<gtk::Button>,
    choice_draft_hint: Option<gtk::Label>,
}

/// The page's widgets. The search field and the columns are built once, so
/// a redraw takes no focus from what the person types.
pub struct OwnerInboxPage {
    pub root: gtk::Box,
    pub search: gtk::SearchEntry,
    filter: gtk::MenuButton,
    filter_label: gtk::Box,
    filter_menu: gtk::Box,
    status: gtk::Box,
    pub list: gtk::Box,
    pub detail: gtk::Box,
    undo: gtk::Box,
    /// What the page was last drawn from.
    drawn: RefCell<String>,
    /// The selected question's answer, kept across redraws so a listing
    /// that arrives while the person types takes nothing from them.
    answer: gtk::TextBuffer,
    /// The item `answer` is for.
    answer_for: RefCell<Option<String>>,
    controls: RefCell<OwnerInboxControls>,
    /// Details and Raw request, open for the request shown.
    details: Cell<bool>,
    raw: Cell<bool>,
    /// How long a decision waits for Undo; tests shorten it.
    pub undo_window: Cell<std::time::Duration>,
    /// The request a session was opened from, for that session's
    /// "Back to the approval in Inbox".
    pub session_origin: RefCell<Option<String>>,
}

impl OwnerInboxPage {
    pub fn build(app: &App) -> OwnerInboxPage {
        let page = view::build(app);
        page.root.set_hexpand(true);
        page.root.set_vexpand(true);
        page
    }

    /// The typed answer.
    pub fn answer_text(&self) -> String {
        let (start, end) = self.answer.bounds();
        self.answer.text(&start, &end, false).to_string()
    }

    /// Types an answer, as the person would.
    pub fn set_answer_text(&self, value: &str) {
        self.answer.set_text(value);
    }
}

impl App {
    /// Reads the inbox; the poll timer asks every tick, since the core
    /// answers from what it last listed.
    pub fn refresh_owner_inbox(&self) {
        let epoch = self.with_state(|state| state.owner_inbox.read_epoch());
        self.once::<method::OwnerInboxStatus>(
            "owner_inbox",
            NoParams {},
            App::refresh_owner_inbox,
            move |app, result| {
                if app.with_state(|state| state.owner_inbox.read_epoch()) != epoch {
                    return;
                }
                match result {
                    Ok(state) => {
                        if app.update_state(|data| data.owner_inbox.apply_read(epoch, state)) {
                            app.owner_inbox_changed();
                        }
                    }
                    Err(error) if error.kind() == Some(ErrorKind::NotSignedIn) => {
                        app.update_state(|state| state.owner_inbox.clear());
                        app.owner_inbox_changed();
                    }
                    // Any other failure keeps what was last read.
                    Err(_) => {}
                }
            },
        );
    }

    /// The sidebar's count and, while it shows, the page.
    fn owner_inbox_changed(&self) {
        if self.shell().is_none() {
            return;
        }
        self.render_sidebar();
        if self.page() == Page::Home {
            self.render_skip_panel();
        }
        if self.page() == Page::OwnerInbox {
            self.render_owner_inbox();
        }
        self.render_session_request();
        if self.page() == Page::Home {
            self.render_running_now();
        }
    }

    /// Opens the item a notification's link names; false for any other link.
    pub fn open_owner_inbox_link(&self, link: &str) -> bool {
        let Some(id) = owner_inbox_link_item(link) else {
            return false;
        };
        self.update_state(|state| {
            if !state.owner_inbox.open_item(id) {
                state.owner_inbox.wanted = Some(id.to_string());
            }
        });
        self.window().present();
        if self.page() == Page::OwnerInbox {
            self.owner_inbox_changed();
        } else {
            self.go(Page::OwnerInbox);
        }
        self.refresh_owner_inbox();
        true
    }

    /// Selects a listed request in the detail.
    pub fn select_owner_inbox_item(&self, id: &str) {
        self.update_state(|state| state.owner_inbox.set_open(Some(id.to_string())));
        self.render_owner_inbox();
    }

    /// The next or previous request (J/K, the arrow keys).
    pub(super) fn step_owner_inbox(&self, offset: isize) {
        self.update_state(|state| state.owner_inbox.step(offset));
        self.render_owner_inbox();
    }

    pub(super) fn set_owner_inbox_filter(&self, filter: crate::models::OwnerInboxFilter) {
        self.update_state(|state| state.owner_inbox.filter = filter);
        self.render_owner_inbox();
    }

    pub fn set_owner_inbox_tab(&self, tab: OwnerInboxTab) {
        self.update_state(|state| {
            state.owner_inbox.tab = tab;
            state.owner_inbox.set_open(None);
        });
        self.render_owner_inbox();
    }

    pub fn set_owner_inbox_search(&self, search: &str) {
        let changed = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            let changed = data.search != search;
            data.search = search.to_string();
            changed
        });
        if changed {
            self.render_owner_inbox();
        }
    }

    /// Approves or denies after the Undo window (A, D, the decision bar).
    pub fn hold_owner_inbox_decision(&self, id: &str, decision: OwnerInboxDecision) {
        let outcome = match decision {
            OwnerInboxDecision::Approve => OwnerInboxOutcomeWord::Approved,
            OwnerInboxDecision::Deny => OwnerInboxOutcomeWord::Denied,
        };
        let now = chrono::Utc::now();
        let ok = self.with_state(|state| {
            state.owner_inbox.item(id).is_some_and(|item| {
                item.kind == OwnerInboxKind::Approval && !owner_inbox_expired(item, now)
            })
        });
        if ok {
            self.send_held_owner_inbox_now();
        }
        let held = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            if ok {
                data.hold(id, outcome, None)
            } else {
                None
            }
        });
        if let Some(held) = held {
            self.schedule_owner_inbox(held);
        }
    }

    /// Sends the typed answer after the Undo window.
    pub fn hold_owner_inbox_answer(&self, id: &str) {
        let Some(shell) = self.shell() else {
            return;
        };
        let answer = shell.owner_inbox.answer_text();
        let question = self.with_state(|state| {
            state
                .owner_inbox
                .item(id)
                .is_some_and(|item| item.kind == OwnerInboxKind::Question)
        });
        if !owner_inbox_answer_ok(&answer) || !question {
            return;
        }
        // Words sent beside ticked choices go with them, as Submit sends them.
        let picked = self.with_state(|state| {
            let data = &state.owner_inbox;
            let ticks = data.item(id).is_some_and(|item| item.multi_select && item.allow_other);
            if ticks {
                data.picked_on(id).to_vec()
            } else {
                Vec::new()
            }
        });
        if !picked.is_empty() {
            if self.hold_owner_inbox_choices(id, picked, Some(answer.trim().to_string())) {
                shell.owner_inbox.set_answer_text("");
            }
            return;
        }
        self.send_held_owner_inbox_now();
        let held = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            if data.item(id).is_some_and(|item| item.kind == OwnerInboxKind::Question) {
                data.hold(id, OwnerInboxOutcomeWord::Answered, Some(answer.clone()))
            } else {
                None
            }
        });
        if let Some(held) = held {
            if shell.owner_inbox.answer_for.borrow().as_deref() == Some(id) {
                shell.owner_inbox.set_answer_text("");
            }
            self.schedule_owner_inbox(held);
        }
    }

    /// Takes back the held decision (Undo, Ctrl+Z); an answer comes back too.
    pub fn undo_owner_inbox(&self) {
        let Some(held) = self.update_state(|state| state.owner_inbox.undo()) else {
            return;
        };
        if let Some(shell) = self.shell() {
            shell
                .owner_inbox
                .answer_for
                .replace(Some(held.item.request_id.clone()));
            // A picked choice comes back as the choices, with only the words typed.
            shell.owner_inbox.set_answer_text(held.typed().unwrap_or_default());
        }
        self.render_owner_inbox();
    }

    fn schedule_owner_inbox(&self, held: OwnerInboxHeld) {
        self.render_owner_inbox();
        let window = self
            .shell()
            .map(|shell| shell.owner_inbox.undo_window.get())
            .unwrap_or(OWNER_INBOX_UNDO_WINDOW);
        let epoch = self.with_state(|state| state.owner_inbox.owner_epoch());
        let token = held.token;
        let commit = self.on(move |app| app.commit_owner_inbox(token, epoch));
        gtk::glib::timeout_add_local_once(window, commit);
    }

    /// The next decision ends the earlier one's Undo window and sends it,
    /// as on iOS, so a list can be worked through without waiting.
    fn send_held_owner_inbox_now(&self) {
        let (token, epoch) = self.with_state(|state| {
            let data = &state.owner_inbox;
            (data.held().map(|held| held.token), data.owner_epoch())
        });
        if let Some(token) = token {
            self.commit_owner_inbox(token, epoch);
        }
    }

    /// Sends a held decision once its window has passed.
    fn commit_owner_inbox(&self, token: u64, epoch: u64) {
        let released = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            (data.owner_epoch() == epoch)
                .then(|| data.release(token))
                .flatten()
        });
        if let Some(held) = released {
            self.send_owner_inbox_held(held, epoch);
        }
    }

    /// Sends a released decision if the request is still the one shown.
    /// One send at a time: a decision made while another is on its way
    /// waits for it.
    fn send_owner_inbox_held(&self, held: OwnerInboxHeld, epoch: u64) {
        let busy = self.with_state(|state| {
            let data = &state.owner_inbox;
            (data.owner_epoch() == epoch).then(|| data.sending.is_some())
        });
        match busy {
            None => return,
            Some(true) => {
                let retry = self.on(move |app| app.send_owner_inbox_held(held.clone(), epoch));
                gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(50), retry);
                return;
            }
            Some(false) => {}
        }
        let now = chrono::Utc::now();
        let current = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            let id = held.item.request_id.clone();
            if owner_inbox_still_as_shown(&held.item, data.item(&id), now) {
                return true;
            }
            if data.item(&id).is_some() {
                data.set_open(Some(id));
                data.notice = Some(
                    if owner_inbox_expired(&held.item, now) {
                        OWNER_INBOX_EXPIRED
                    } else {
                        OWNER_INBOX_CHANGED
                    }
                    .into(),
                );
            }
            false
        });
        if !current {
            self.render_owner_inbox();
            return;
        }
        let id = held.item.request_id.clone();
        if !self.start_owner_inbox_send(&id) {
            return;
        }
        // Picked choices go as their ids, with only the words typed beside
        // them, never with the labels shown.
        let answer = held.typed().map(str::to_string);
        match (answer, held.choice_ids.is_empty()) {
            (answer, false) | (answer @ Some(_), true) => {
                let params = OwnerInboxAnswerParams {
                    request_id: id.clone(),
                    answer,
                    choice_ids: held.choice_ids.clone(),
                };
                self.view_call::<method::OwnerInboxAnswer>(params, move |app, result| match result {
                    Ok(state) => app.owner_inbox_recorded(held.clone(), state, epoch),
                    Err(error) => app.owner_inbox_refused(&held, &error, epoch),
                });
            }
            (None, true) => {
                let decision = if held.outcome == OwnerInboxOutcomeWord::Approved {
                    OwnerInboxDecision::Approve
                } else {
                    OwnerInboxDecision::Deny
                };
                let params = OwnerInboxDecideParams {
                    request_id: id.clone(),
                    decision,
                };
                self.view_call::<method::OwnerInboxDecide>(params, move |app, result| match result {
                    Ok(decided) => app.owner_inbox_recorded(held.clone(), decided.state, epoch),
                    Err(error) => app.owner_inbox_refused(&held, &error, epoch),
                });
            }
        }
    }

    /// Whether an answer from the core still belongs to the inbox shown: a
    /// change of account or workspace since the call drops it.
    fn owner_inbox_current(&self, epoch: u64) -> bool {
        self.with_state(|state| state.owner_inbox.owner_epoch() == epoch)
    }

    fn owner_inbox_recorded(&self, held: OwnerInboxHeld, state: OwnerInboxState, epoch: u64) {
        if !self.owner_inbox_current(epoch) {
            return;
        }
        self.update_state(|data| {
            data.owner_inbox.record(held, chrono::Utc::now());
            data.owner_inbox.apply(state);
        });
        self.owner_inbox_changed();
    }

    /// A refusal keeps the request: it is selected again, with its answer.
    fn owner_inbox_refused(&self, held: &OwnerInboxHeld, error: &CoreError, epoch: u64) {
        if !self.owner_inbox_current(epoch) {
            return;
        }
        let id = held.item.request_id.as_str();
        self.owner_inbox_failed(id, error);
        let kept = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            let kept = data.item(id).is_some();
            if kept {
                data.set_open(Some(id.to_string()));
            }
            kept
        });
        if let (true, Some(answer), Some(shell)) = (kept, held.typed(), self.shell()) {
            shell.owner_inbox.answer_for.replace(Some(id.to_string()));
            shell.owner_inbox.set_answer_text(answer);
        }
        self.render_owner_inbox();
    }

    /// Sends the open question's answer.
    pub fn send_owner_inbox_answer(&self, id: &str) {
        let Some(answer) = self.shell().map(|shell| shell.owner_inbox.answer_text()) else {
            return;
        };
        if !owner_inbox_answer_ok(&answer) || !self.start_owner_inbox_send(id) {
            return;
        }
        let params = OwnerInboxAnswerParams {
            request_id: id.to_string(),
            answer: Some(answer),
            choice_ids: Vec::new(),
        };
        let id = id.to_string();
        let epoch = self.with_state(|state| state.owner_inbox.owner_epoch());
        self.view_call::<method::OwnerInboxAnswer>(params, move |app, result| {
            if !app.owner_inbox_current(epoch) {
                return;
            }
            match result {
                Ok(state) => app.owner_inbox_settled(&id, state),
                Err(error) => app.owner_inbox_failed(&id, &error),
            }
        });
    }

    /// Approves or denies an approval request.
    pub fn decide_owner_inbox(&self, id: &str, decision: OwnerInboxDecision) {
        if !self.start_owner_inbox_send(id) {
            return;
        }
        let params = OwnerInboxDecideParams {
            request_id: id.to_string(),
            decision,
        };
        let id = id.to_string();
        let epoch = self.with_state(|state| state.owner_inbox.owner_epoch());
        self.view_call::<method::OwnerInboxDecide>(params, move |app, result| {
            if !app.owner_inbox_current(epoch) {
                return;
            }
            match result {
                Ok(decided) => app.owner_inbox_settled(&id, decided.state),
                Err(error) => app.owner_inbox_failed(&id, &error),
            }
        });
    }

    /// Marks the item as being sent; false while another send runs.
    fn start_owner_inbox_send(&self, id: &str) -> bool {
        let started = self.update_state(|state| {
            let data = &mut state.owner_inbox;
            if data.sending.is_some() || data.item(id).is_none() {
                return false;
            }
            data.sending = Some(id.to_string());
            data.notice = None;
            true
        });
        if started {
            self.render_owner_inbox();
        }
        started
    }

    fn owner_inbox_settled(&self, id: &str, state: OwnerInboxState) {
        self.update_state(|data| {
            data.owner_inbox.settle(id);
            data.owner_inbox.apply(state);
        });
        if let Some(shell) = self
            .shell()
            .filter(|shell| shell.owner_inbox.answer_for.borrow().as_deref() == Some(id))
        {
            shell.owner_inbox.set_answer_text("");
        }
        self.owner_inbox_changed();
    }

    /// Answered or decided elsewhere, or gone: the item leaves. Expired:
    /// it says so and the list is read again. Anything else keeps it.
    fn owner_inbox_failed(&self, id: &str, error: &CoreError) {
        let outcome = self.update_state(|state| state.owner_inbox.failed(id, error));
        self.owner_inbox_changed();
        if outcome == OwnerInboxOutcome::Expired {
            self.refresh_owner_inbox();
        }
    }

    /// Opens the session of the agent that asked, in Chat. `from` is the
    /// request it was opened from, for the session's Back button.
    /// The title of the session `requester` runs in on this computer, as
    /// the Mac's `ownerInboxSessionTitle`; None when it isn't one of them.
    pub(super) fn owner_inbox_session_title(&self, requester: &str) -> Option<String> {
        self.chat_agents_with_unlisted(true)
            .into_iter()
            .find(|agent| {
                agent
                    .relay_names()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(requester))
            })
            .and_then(|agent| agent.session_title())
    }

    pub(super) fn open_owner_inbox_session(&self, requester: &str, from: Option<&str>) {
        if let Some(shell) = self.shell() {
            *shell.owner_inbox.session_origin.borrow_mut() = from.map(str::to_string);
        }
        let key = self
            .chat_agents_with_unlisted(true)
            .into_iter()
            .find(|agent| {
                agent
                    .relay_names()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(requester))
            })
            .map(|agent| agent.key());
        self.window().present();
        self.show_chat_page(key.as_deref());
    }

    /// Opens the Inbox with this request selected (a session's request
    /// card: Back, Details, Answer in Inbox).
    pub(in crate::ui) fn back_to_owner_inbox(&self, id: &str) {
        if let Some(shell) = self.shell() {
            shell.owner_inbox.session_origin.borrow_mut().take();
        }
        self.set_owner_inbox_tab(OwnerInboxTab::Waiting);
        self.select_owner_inbox_item(id);
        self.go(Page::OwnerInbox);
    }
}
