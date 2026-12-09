//! New messages from agents, as in Pear: a system notification for each,
//! which opens its conversation here; an unread count on the agent's row
//! until you open it; and, when the core offers it, the conversation marked
//! read on Relaycast as you open it, for the iOS app and the dashboard.
//! What counts as new is in `models/chat/inbox.rs`.

use super::super::app::App;
use crate::models::{ChatAgent, CHAT_LINK};
use agent_relay_node::relay::contract::connection::CoreNotification;
use agent_relay_node::relay::contract::directory::MarkReadParams;
use agent_relay_node::relay::contract::method;
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::time::Duration;

/// How often the inbox is read when no change event says to.
const READ_EVERY: Duration = Duration::from_secs(30);

impl App {
    /// Reads the inbox now and every [`READ_EVERY`], while the core offers it.
    pub(super) fn follow_chat_inbox(&self) {
        self.refresh_chat_inbox();
        let weak = self.downgrade();
        glib::timeout_add_local(READ_EVERY, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            app.refresh_chat_inbox();
            glib::ControlFlow::Continue
        });
    }

    /// Reads what is unread, announces what arrived since the last reading
    /// and redraws the counts.
    pub fn refresh_chat_inbox(&self) {
        if !self.bridge().offers(method::MessagesConversations::NAME)
            || !self.with_state(|state| state.connected())
        {
            return;
        }
        self.call::<method::MessagesConversations>(NoParams {}, |app, result| {
            let Ok(listing) = result else {
                return;
            };
            let notices = app
                .with_chat(|page| page.inbox.borrow_mut().update(&listing))
                .unwrap_or_default();
            let arrived = !notices.is_empty();
            let reading = app.shown_peer_unread();
            for notice in notices {
                // The conversation you are reading needs no notification.
                if reading
                    .as_ref()
                    .is_some_and(|(names, _)| names.contains(&notice.peer))
                {
                    continue;
                }
                app.notify(&CoreNotification {
                    title: format!("@{}", notice.peer),
                    body: notice.text,
                    link: Some(format!("{CHAT_LINK}{}", notice.peer)),
                });
            }
            if reading.is_some() {
                app.mark_shown_chat_read();
            }
            app.render_chat();
            // The sessions list shows the counts too: redrawn when a message
            // arrived.
            if arrived && app.page() == super::super::state::Page::Sessions {
                app.render_sessions();
            }
        });
    }

    /// Marks the conversation shown read when you can see it: the window
    /// is in front, on Chat, with that agent chosen.
    pub(in crate::ui) fn mark_shown_chat_read(&self) {
        if let Some((names, _)) = self.shown_peer_unread() {
            self.mark_chat_read(&names);
        }
    }

    /// Coming back to the window marks what it shows read: what arrived
    /// while it was behind others stayed unread until now.
    pub(super) fn mark_chat_read_when_active(&self) {
        let mark = self.on(App::mark_shown_chat_read);
        self.window().connect_is_active_notify(move |window| {
            if window.is_active() {
                mark();
            }
        });
    }

    /// The names of the agent shown and its unread messages, when the
    /// window is in front.
    fn shown_peer_unread(&self) -> Option<(Vec<String>, u64)> {
        if !self.window().is_active() || self.page() != super::super::state::Page::Chat {
            return None;
        }
        let key = self
            .with_chat(|page| page.selected.borrow().clone())
            .flatten()?;
        let names = self.chat_agent(&key)?.relay_names();
        let count = self.chat_unread(&names);
        Some((names, count))
    }

    /// How many messages from the agent going by `names` are unread.
    pub(in crate::ui) fn chat_unread(&self, names: &[String]) -> u64 {
        self.with_chat(|page| page.inbox.borrow().unread_for(names).map(|u| u.count))
            .flatten()
            .unwrap_or(0)
    }

    /// Marks read everything from the agent going by `names`, here and on
    /// every other device.
    pub(super) fn mark_chat_read(&self, names: &[String]) {
        let Some((peer, newest)) = self
            .with_chat(|page| {
                let inbox = page.inbox.borrow();
                let unread = inbox.unread_for(names)?;
                let peer = names
                    .iter()
                    .find(|name| inbox.unread_for(std::slice::from_ref(name)).is_some())?
                    .clone();
                Some((peer, unread.newest_id.clone()?))
            })
            .flatten()
        else {
            return;
        };
        if !self.bridge().offers(method::MessagesMarkRead::NAME) {
            return;
        }
        self.with_chat(|page| page.inbox.borrow_mut().read(&peer));
        self.call::<method::MessagesMarkRead>(
            MarkReadParams {
                message_id: newest,
                expect: None,
            },
            |app, result| {
                // A failed mark leaves it unread; the next reading shows so.
                if result.is_err() {
                    app.refresh_chat_inbox();
                }
            },
        );
    }

    /// Opens the conversation a notification's link names.
    pub fn open_chat_link(&self, link: &str) -> bool {
        let Some(peer) = link.strip_prefix(CHAT_LINK) else {
            return false;
        };
        let key = self
            .chat_agents()
            .into_iter()
            .find(|agent: &ChatAgent| agent.relay_names().iter().any(|name| name == peer))
            .map(|agent| agent.key());
        self.window().present();
        self.show_chat_page(key.as_deref());
        true
    }
}

/// `title` with the unread count beside it, when there is one.
pub(in crate::ui) fn with_unread(title: &gtk::Label, unread: u64) -> gtk::Widget {
    if unread == 0 {
        return title.clone().upcast();
    }
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    title.set_hexpand(false);
    line.append(title);
    line.append(&unread_count(unread));
    line.upcast()
}

/// An unread count, as on a Chat row.
pub(super) fn unread_count(unread: u64) -> gtk::Label {
    let count = gtk::Label::new(Some(&unread.min(99).to_string()));
    count.add_css_class("chat-unread");
    count.set_valign(gtk::Align::Center);
    count.set_tooltip_text(Some(&crate::models::chat_unread_label(unread)));
    count
}
