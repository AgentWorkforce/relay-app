//! Synchronize the visible conversation's unread state across devices.

use super::*;
use agent_relay_node::relay::contract::directory::MarkReadParams;

impl App {
    /// Refresh the visible conversation when the window comes to the front.
    pub(in crate::ui) fn read_chats_when_active(&self) {
        let refresh = self.on(|app| {
            if app.page() == Page::Messages {
                if let Some(shown) = app.shown_chat() {
                    app.refresh_chat(&shown);
                }
            }
        });
        self.window().connect_is_active_notify(move |window| {
            if window.is_active() {
                refresh();
            }
        });
    }

    /// The core said conversations changed: each open one is read.
    pub(in crate::ui) fn refresh_chats(&self) {
        for key in self.open_chats() {
            self.refresh_chat(&key);
        }
    }

    /// Marks the conversation read on every device when you can see it: it
    /// is the one shown, on the Messages page, in the window in front.
    /// Reading the history does not mark it read, so your phone keeps
    /// showing what you have not seen here.
    pub(super) fn mark_chat_seen(&self, chat: &Rc<Chat>, history: &History) {
        if !self.window().is_active()
            || !self.bridge().offers(method::MessagesMarkRead::NAME)
            || self.page() != Page::Messages
            || self.shown_chat().as_deref() != Some(chat.key.as_str())
        {
            return;
        }
        // Relaycast's message ids are increasing integers in decimal.
        let Some(newest) = history
            .messages
            .iter()
            .filter(|message| !message.mine)
            .map(|message| message.id.clone())
            .max_by(|a, b| (a.len(), a).cmp(&(b.len(), b)))
        else {
            return;
        };
        {
            let mut state = chat.state.borrow_mut();
            if state.marked_read.as_ref() == Some(&newest) {
                return;
            }
            state.marked_read = Some(newest.clone());
        }
        let chat = Rc::downgrade(chat);
        self.call::<method::MessagesMarkRead>(
            MarkReadParams {
                message_id: newest.clone(),
                expect: None,
            },
            move |_, result| {
                // Not marked: the next read tries again.
                if let (Err(_), Some(chat)) = (result, chat.upgrade()) {
                    let mut state = chat.state.borrow_mut();
                    if state.marked_read.as_ref() == Some(&newest) {
                        state.marked_read = None;
                    }
                }
            },
        );
    }
}
