//! Sending from the Chat page. A session on the relay is messaged at its
//! exact address; one that is not joins it first (`agents.register`, as
//! the Receive messages switch does), then gets the message. The box
//! clears at once and a refusal puts the text back.

use super::super::app::App;
use crate::bridge::CoreError;
use crate::models::{
    chat_attachment_lines, recipient_params, session_delivery_note, DeliveryTone,
    CHAT_FILES_NEED_CORE, CHAT_JOINING, CHAT_NO_ROUTE, CHAT_SENDING, CHAT_SEND_UNCONFIRMED,
    OWNER_INPUT_REFUSED,
};
use agent_relay_node::relay::contract::agents::RegisterParams;
use agent_relay_node::relay::contract::directory::{SendParams, SentMessage};
use agent_relay_node::relay::contract::method;
use agent_relay_node::relay::store::Target;
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Sends what is typed to the agent shown.
    pub(super) fn send_chat_message(&self) {
        let Some((key, typed, attached)) = self
            .with_chat(|page| {
                let key = page.selected.borrow().clone()?;
                let typed = page.composer.input.text().trim().to_string();
                let attached = !page.composer.files.borrow().is_empty();
                ((!typed.is_empty() || attached) && !page.sending.get())
                    .then_some((key, typed, attached))
            })
            .flatten()
        else {
            return;
        };
        let Some(agent) = self.chat_agent(&key) else {
            return;
        };
        // The core refuses what you type to it: nothing is sent, and what
        // is typed stays.
        if agent.refuses_owner_input() {
            self.with_chat(|page| page.composer.note.set_text(OWNER_INPUT_REFUSED));
            return;
        }
        // How the message reaches the agent is settled before the box
        // changes: with no way to it, what is typed stays and the box
        // stays usable.
        let route = match (agent.address(), agent.local()) {
            (Some(address), _) => Route::Address(address),
            (None, Some((_, session))) => Route::Join(session.target.clone()),
            (None, None) => {
                self.with_chat(|page| page.composer.note.set_text(CHAT_NO_ROUTE));
                return;
            }
        };
        // An agent on this computer opens the files where they are, so they
        // go as lines in the message. One elsewhere needs the core to carry
        // them (relay#2242): until then they are named as unsent.
        let here = agent.local().is_some();
        if !here && typed.is_empty() {
            self.with_chat(|page| page.composer.note.set_text(CHAT_FILES_NEED_CORE));
            return;
        }
        let files = self
            .with_chat(|page| page.composer.take())
            .unwrap_or_default();
        let unsent = attached && !here;
        let body = match (here && !files.is_empty(), typed.is_empty()) {
            (true, true) => chat_attachment_lines(&files),
            (true, false) => format!("{typed}\n\n{}", chat_attachment_lines(&files)),
            (false, _) => typed,
        };
        self.with_chat(|page| {
            page.unsent_files.set(unsent);
            page.sending.set(true);
            page.composer.send.set_sensitive(false);
            page.composer.input.set_text("");
            page.thread.add_pending(&body);
            page.thread.set_status(None);
            clear_error(&page.composer.note);
            page.composer.note.set_text(match route {
                Route::Address(_) => CHAT_SENDING,
                Route::Join(_) => CHAT_JOINING,
            });
        });
        match route {
            Route::Address(address) => self.deliver_chat(&key, address, body),
            Route::Join(target) => self.join_then_send(agent.key(), target, body),
        }
    }

    fn join_then_send(&self, key: String, target: Target, body: String) {
        self.update_state(|state| {
            state.wanted.insert(key.clone(), true);
        });
        let generation = self.with_state(|state| state.generation);
        self.call::<method::AgentsRegister>(
            RegisterParams {
                target,
                name: None,
                description: None,
            },
            move |app, result| match result {
                // An answer from before a reconnect still frees the box.
                _ if app.with_state(|state| state.generation) != generation => {
                    app.chat_send_interrupted(&key, &body);
                }
                Ok(registered) => {
                    let address = registered.address.clone();
                    app.remember_receive_registration(&key, Some(registered));
                    app.refresh_local();
                    app.deliver_chat(&key, address, body);
                }
                Err(error) => {
                    app.update_state(|state| {
                        state.wanted.remove(&key);
                    });
                    app.chat_send_failed(&key, &body, &error);
                }
            },
        );
    }

    fn deliver_chat(&self, key: &str, address: String, body: String) {
        let recipient = recipient_params(&address);
        let key = key.to_string();
        let generation = self.with_state(|state| state.generation);
        self.call::<method::MessagesSend>(
            SendParams {
                to: recipient.to,
                address: recipient.address,
                text: body.clone(),
                reply_to: None,
                expect: None,
            },
            move |app, result: Result<SentMessage, CoreError>| match result {
                // An answer from before a reconnect still frees the box.
                _ if app.with_state(|state| state.generation) != generation => {
                    app.chat_send_interrupted(&key, &body);
                }
                Ok(sent) => {
                    let refused = app
                        .chat_agent(&key)
                        .is_some_and(|agent| agent.refuses_owner_input());
                    let (note, tone) = session_delivery_note(
                        sent.recipient.message,
                        Some(&sent.recipient),
                        refused,
                    );
                    let failed = refused && tone == DeliveryTone::Failed;
                    let note = if app
                        .with_chat(|page| page.unsent_files.replace(false))
                        .unwrap_or(false)
                    {
                        CHAT_FILES_NEED_CORE
                    } else {
                        note
                    };
                    app.with_chat(|page| {
                        page.sending.set(false);
                        page.composer.send.set_sensitive(true);
                        if page.selected.borrow().as_deref() == Some(key.as_str()) {
                            page.thread.set_status(Some(note.to_string()));
                            page.composer.note.set_text(note);
                            if failed {
                                page.composer.note.add_css_class("error");
                            }
                        }
                    });
                    app.render_chat();
                }
                Err(error) => app.chat_send_failed(&key, &body, &error),
            },
        );
    }

    /// The connection changed before the send was answered: the box is
    /// usable again, with what was typed back in it, and the note says the
    /// send was not confirmed, since it may have arrived.
    fn chat_send_interrupted(&self, key: &str, body: &str) {
        self.with_chat(|page| {
            page.sending.set(false);
            page.unsent_files.set(false);
            page.composer.send.set_sensitive(true);
            if page.selected.borrow().as_deref() != Some(key) {
                return;
            }
            page.thread.clear_pending();
            page.thread.stop_working();
            if page.composer.input.text().trim().is_empty() {
                page.composer.input.set_text(body);
            }
            page.thread.set_status(Some(CHAT_SEND_UNCONFIRMED.to_string()));
            page.composer.note.set_text(CHAT_SEND_UNCONFIRMED);
        });
        self.render_chat();
    }

    fn chat_send_failed(&self, key: &str, body: &str, error: &CoreError) {
        self.with_chat(|page| {
            page.sending.set(false);
            page.composer.send.set_sensitive(true);
            if page.selected.borrow().as_deref() != Some(key) {
                return;
            }
            page.thread.clear_pending();
            page.thread.stop_working();
            if page.composer.input.text().trim().is_empty() {
                page.composer.input.set_text(body);
            }
            page.thread.set_status(Some(error.message.clone()));
            page.composer.note.set_text(&error.message);
            page.composer.note.add_css_class("error");
        });
    }
}

/// How a message reaches the agent shown.
enum Route {
    /// Its exact address on the relay.
    Address(String),
    /// A session on this computer that joins the relay first.
    Join(Target),
}

/// The note's error look ends with the next send.
fn clear_error(note: &gtk::Label) {
    note.remove_css_class("error");
}
