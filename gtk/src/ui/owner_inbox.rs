//! Needs your input (`Page::OwnerInbox`): the questions and approval
//! requests the person's own agents are waiting on, read from desktop-core's
//! `owner_inbox.*`. An item opens in place: a question takes an answer, an
//! approval request Approve or Deny, and a link opens the agent's session.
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
use crate::models::{owner_inbox_answer_ok, owner_inbox_link_item, OwnerInboxOutcome};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxAnswerParams, OwnerInboxDecideParams, OwnerInboxDecision, OwnerInboxState,
};
use agent_relay_node::relay::contract::NoParams;
use agent_relay_node::relay::protocol::ErrorKind;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;

mod review;
mod view;

/// The page's widgets.
pub struct OwnerInboxPage {
    pub root: gtk::Box,
    /// What the page was last drawn from.
    drawn: RefCell<String>,
    /// The open question's answer, kept across redraws so a listing that
    /// arrives while the person types takes nothing from them.
    answer: gtk::TextBuffer,
    /// The item `answer` is for.
    answer_for: RefCell<Option<String>>,
    review: RefCell<Option<review::Staged>>,
}

impl OwnerInboxPage {
    pub fn build() -> OwnerInboxPage {
        let root = super::widgets::vbox(0, &["owner-inbox-page"]);
        root.set_hexpand(true);
        root.set_vexpand(true);
        OwnerInboxPage {
            root,
            drawn: RefCell::default(),
            answer: gtk::TextBuffer::new(None),
            answer_for: RefCell::default(),
            review: RefCell::default(),
        }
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

    /// Opens a listed item in place, or closes the one open.
    pub(super) fn toggle_owner_inbox_item(&self, id: &str) {
        self.update_state(|state| {
            let data = &mut state.owner_inbox;
            if data.open.as_deref() == Some(id) {
                data.open = None;
                data.picked.clear();
            } else {
                data.open_item(id);
            }
        });
        self.render_owner_inbox();
    }

    pub(super) fn set_owner_inbox_filter(&self, filter: crate::models::OwnerInboxFilter) {
        self.update_state(|state| state.owner_inbox.filter = filter);
        self.render_owner_inbox();
    }

    /// Sends the open question's typed answer.
    pub fn send_owner_inbox_answer(&self, id: &str) {
        let Some(answer) = self.shell().map(|shell| shell.owner_inbox.answer_text()) else {
            return;
        };
        if !owner_inbox_answer_ok(&answer) {
            return;
        }
        self.send_owner_inbox(id, Some(answer), Vec::new());
    }

    /// Sends the choices ticked on the open multi-select question.
    pub fn submit_owner_inbox_choices(&self, id: &str) {
        let picked = self.with_state(|state| {
            let data = &state.owner_inbox;
            if data.open.as_deref() == Some(id) {
                data.picked.clone()
            } else {
                Vec::new()
            }
        });
        if !picked.is_empty() {
            self.send_owner_inbox(id, None, picked);
        }
    }

    /// Answers a question with one of its choices, in one tap.
    pub fn answer_owner_inbox_choice(&self, id: &str, choice_id: &str) {
        self.send_owner_inbox(id, None, vec![choice_id.to_string()]);
    }

    /// Ticks or unticks a choice of the open multi-select question.
    pub(super) fn toggle_owner_inbox_choice(&self, choice_id: &str) {
        self.update_state(|state| state.owner_inbox.toggle_choice(choice_id));
        self.render_owner_inbox();
    }

    fn send_owner_inbox(&self, id: &str, answer: Option<String>, choice_ids: Vec<String>) {
        if !self.start_owner_inbox_send(id) {
            return;
        }
        let params = OwnerInboxAnswerParams {
            request_id: id.to_string(),
            answer,
            choice_ids,
        };
        let id = id.to_string();
        self.view_call::<method::OwnerInboxAnswer>(params, move |app, result| match result {
            Ok(state) => app.owner_inbox_settled(&id, state),
            Err(error) => app.owner_inbox_failed(&id, &error),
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
        self.view_call::<method::OwnerInboxDecide>(params, move |app, result| match result {
            Ok(decided) => app.owner_inbox_settled(&id, decided.state),
            Err(error) => app.owner_inbox_failed(&id, &error),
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

    /// Opens the session of the agent that asked, in Chat.
    pub(super) fn open_owner_inbox_session(&self, requester: &str) {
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
}
