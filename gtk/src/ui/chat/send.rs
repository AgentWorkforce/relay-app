//! Sending from the Chat page. A session on the relay is messaged at its
//! exact address; one that is not joins it first (`agents.register`, as
//! the Receive messages switch does), then gets the message. The box
//! clears at once and a refusal puts the text back.

use super::super::app::App;
use crate::bridge::CoreError;
use crate::models::{
    chat_attachment_lines, delivery_note, recipient_params, T3ChatPeer, CHAT_FILES_NEED_CORE,
    CHAT_JOINING, CHAT_NO_ROUTE, CHAT_SENDING, CHAT_SEND_UNCONFIRMED, CHAT_T3_UNAVAILABLE,
};
use agent_relay_node::relay::contract::agents::RegisterParams;
use agent_relay_node::relay::contract::directory::{
    MessagingOwner, RecipientParams, SendParams, SentMessage,
};
use agent_relay_node::relay::contract::method;
use agent_relay_node::relay::state::SignInState;
use agent_relay_node::relay::store::Target;
use gtk::{glib, prelude::*};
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
        if agent.t3_peer().is_some() && !agent.can_send() {
            return;
        }
        // How the message reaches the agent is settled before the box
        // changes: with no way to it, what is typed stays and the box
        // stays usable.
        let route = match (agent.t3_peer(), agent.address(), agent.local()) {
            (Some(peer), _, _) => Route::T3(peer),
            (None, Some(address), _) => Route::Address(address),
            (None, None, Some((_, session))) => Route::Join(session.target.clone()),
            (None, None, None) => {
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
            page.t3_message_id.borrow_mut().take();
            page.sending.set(true);
            page.composer.send.set_sensitive(false);
            page.composer.input.set_text("");
            page.thread.add_pending(&body);
            page.thread.set_status(None);
            clear_error(&page.composer.note);
            page.composer.note.set_text(match &route {
                Route::Address(_) | Route::T3(_) => CHAT_SENDING,
                Route::Join(_) => CHAT_JOINING,
            });
        });
        match route {
            Route::Address(address) => self.deliver_chat(&key, address, body, None),
            Route::T3(peer) => self.send_to_t3_peer(key, peer, body),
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
                    app.deliver_chat(&key, address, body, None);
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

    fn send_to_t3_peer(&self, key: String, peer: T3ChatPeer, body: String) {
        let Some(owner) = self.with_state(|state| {
            let account = state.account();
            if account.state != SignInState::SignedIn || account.needs_sign_in {
                return None;
            }
            Some(MessagingOwner {
                site_url: account.site_url?,
                workspace_id: account.workspace_id?,
                user_id: account.person?.id?,
            })
        }) else {
            self.chat_send_failed(
                &key,
                &body,
                &CoreError::unavailable_because("Sign in to Agent Relay to send a message."),
            );
            return;
        };
        let generation = self.with_state(|state| state.generation);
        self.call::<method::RosterGet>(
            RecipientParams {
                address: Some(peer.address.clone()),
                to: None,
                message_id: None,
            },
            move |app, result| {
                if app.with_state(|state| state.generation) != generation {
                    app.chat_send_interrupted(&key, &body);
                } else if result
                    .as_ref()
                    .is_ok_and(|recipient| peer.is_available_in(recipient))
                {
                    app.deliver_chat(&key, peer.address, body, Some(owner));
                } else {
                    app.chat_send_failed(
                        &key,
                        &body,
                        &CoreError::unavailable_because(CHAT_T3_UNAVAILABLE),
                    );
                    app.refresh_roster();
                }
            },
        );
    }

    fn deliver_chat(
        &self,
        key: &str,
        address: String,
        body: String,
        expect: Option<MessagingOwner>,
    ) {
        let recipient = recipient_params(&address);
        let key = key.to_string();
        let generation = self.with_state(|state| state.generation);
        let t3 = expect.is_some();
        self.call::<method::MessagesSend>(
            SendParams {
                to: recipient.to,
                address: recipient.address,
                text: body.clone(),
                reply_to: None,
                expect,
            },
            move |app, result: Result<SentMessage, CoreError>| match result {
                // An answer from before a reconnect still frees the box.
                _ if app.with_state(|state| state.generation) != generation => {
                    app.chat_send_interrupted(&key, &body);
                }
                Ok(sent) => {
                    let t3_message = if t3 { sent.message_id.clone() } else { None };
                    let (note, _) = delivery_note(sent.recipient.message, Some(&sent.recipient));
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
                            *page.t3_message_id.borrow_mut() = t3_message.clone();
                            page.thread.set_status(Some(note.to_string()));
                            page.composer.note.set_text(note);
                        }
                    });
                    if let Some(message_id) = t3_message {
                        app.recheck_t3_delivery(key, address, message_id, generation);
                    }
                    app.render_chat();
                }
                Err(error) => app.chat_send_failed(&key, &body, &error),
            },
        );
    }

    fn recheck_t3_delivery(
        &self,
        key: String,
        address: String,
        message_id: String,
        generation: u64,
    ) {
        glib::timeout_add_local_once(
            std::time::Duration::from_secs(2),
            self.on(move |app| {
                if !app.shows_t3_delivery(&key, &message_id, generation) {
                    return;
                }
                let key = key.clone();
                let id = message_id.clone();
                app.call::<method::RosterGet>(
                    RecipientParams {
                        address: Some(address.clone()),
                        to: None,
                        message_id: Some(id.clone()),
                    },
                    move |app, result| {
                        if !app.shows_t3_delivery(&key, &id, generation) {
                            return;
                        }
                        let Ok(recipient) = result else {
                            return;
                        };
                        let Some(state) = recipient.message else {
                            return;
                        };
                        let (note, _) = delivery_note(Some(state), Some(&recipient));
                        app.with_chat(|page| {
                            page.thread.set_status(Some(note.to_string()));
                            page.composer.note.set_text(note);
                        });
                    },
                );
            }),
        );
    }

    fn shows_t3_delivery(&self, key: &str, message_id: &str, generation: u64) -> bool {
        self.with_state(|state| state.generation) == generation
            && self.with_chat(|page| {
                page.selected.borrow().as_deref() == Some(key)
                    && page.t3_message_id.borrow().as_deref() == Some(message_id)
            }) == Some(true)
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
    T3(T3ChatPeer),
    /// A session on this computer that joins the relay first.
    Join(Target),
}

/// The note's error look ends with the next send.
fn clear_error(note: &gtk::Label) {
    note.remove_css_class("error");
}
