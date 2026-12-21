//! The signed-in pages beside Settings: Sessions, Chat, Agents and Messages. Each is built
//! once into the page stack and redrawn from the window's state
//! ([`super::state::State`]) when what it lists changes.

use super::agents_page::AgentsPage;
use super::app::App;
use super::chat::ChatPage;
use super::messages::MessagesPage;
use super::sessions_page::SessionsPage;
use super::state::{Page, Pane};
use gtk::prelude::*;
use gtk4 as gtk;

/// The pages' roots.
pub struct Pages {
    pub sessions: SessionsPage,
    pub chat: ChatPage,
    pub agents: AgentsPage,
    pub messages: MessagesPage,
}

impl Pages {
    pub fn build() -> Pages {
        Pages {
            sessions: SessionsPage::build(),
            chat: ChatPage::build(),
            agents: AgentsPage::build(),
            messages: MessagesPage::build(),
        }
    }

    pub fn named(&self) -> [(&'static str, gtk::Widget); 4] {
        [
            (
                Page::Sessions.stack_name(),
                self.sessions.root.clone().upcast(),
            ),
            (Page::Chat.stack_name(), self.chat.root.clone().upcast()),
            (Page::Agents.stack_name(), self.agents.root.clone().upcast()),
            (
                Page::Messages.stack_name(),
                self.messages.root.clone().upcast(),
            ),
        ]
    }
}

impl App {
    /// Draws the page shown.
    pub fn render_page(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if !self.with_state(|state| state.connected()) {
            return;
        }
        let page = self.page();
        shell.page_stack.set_visible_child_name(page.stack_name());
        let error = self.with_state(|state| state.page_error.clone());
        shell.page_error.set_tooltip_text(error.as_deref());
        shell.page_error.set_visible(error.is_some());
        match page {
            Page::Sessions => self.render_sessions(),
            Page::Chat => self.render_chat(),
            Page::Agents => self.render_agents(),
            Page::Messages => self.render_messages(),
            Page::Settings(_) => self.render_settings(),
        }
    }

    pub fn refresh_page(&self) {
        match self.page() {
            Page::Sessions => {
                self.refresh_uploader(true);
                self.refresh_local();
            }
            Page::Chat => self.refresh_chat_page(),
            Page::Agents => self.refresh_task_tree(),
            Page::Messages => {
                if let Some(shown) = self.shown_chat() {
                    self.ask_chat(&shown);
                }
            }
            Page::Settings(Pane::Tools) => self.refresh_provider_preferences(),
            Page::Settings(Pane::Relay) => {
                self.load_settings();
                self.refresh_claude_delivery();
                self.refresh_local();
            }
            Page::Settings(Pane::General) => {
                self.load_settings();
                self.refresh_service();
            }
            Page::Settings(_) => self.load_settings(),
        }
    }
}
