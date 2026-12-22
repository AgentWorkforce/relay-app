//! Asking the Orchestrator about the open session answers in place, in a
//! card under the question; only Continue in Orchestrator leaves the page.
use super::ask::SESSION_SUGGESTIONS;
use crate::ui::orchestrator_ask::{dismiss_inline, InlineCard, InlineQuestion};
use super::*;

impl App {
    /// The Orchestrator button beside Open in Terminal opens and closes the
    /// question; / opens it from anywhere in the conversation.
    pub(in crate::ui) fn connect_session_ask_toggle(&self, toggle: &gtk::ToggleButton, page: &ChatPage) {
        let (app, entry) = (self.clone(), page.ask.clone());
        toggle.connect_toggled(move |toggle| {
            app.render_chat();
            if toggle.is_active() {
                entry.grab_focus();
            }
        });
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
        let (app, toggle) = (self.clone(), toggle.clone());
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("slash"),
            Some(gtk::CallbackAction::new(move |_, _| {
                if !app.skip_enabled() {
                    return glib::Propagation::Proceed;
                }
                toggle.set_active(true);
                glib::Propagation::Stop
            })),
        ));
        page.thread.view.add_controller(shortcuts);
    }

    /// Connects the session's question, its card and the suggestions.
    pub(super) fn connect_session_ask(&self, entry: &gtk::Entry, card: &InlineCard) {
        self.connect_inline_card(card);
        let app = self.clone();
        let (field, shown) = (entry.clone(), card.clone());
        entry.connect_activate(move |_| {
            let text = field.text().trim().to_string();
            if !text.is_empty() && app.ask_session_inline(&shown, &text) {
                field.set_text("");
            }
        });
        for question in SESSION_SUGGESTIONS {
            let (app, shown, field) = (self.clone(), card.clone(), entry.clone());
            let chip = widgets::button(question, &["session-ask-suggestion"], move || {
                if app.ask_session_inline(&shown, question) {
                    field.set_text("");
                }
            });
            card.suggestions.append(&chip);
        }
        let suggestions = card.clone();
        let focus = gtk::EventControllerFocus::new();
        let field = entry.clone();
        focus.connect_enter(move |_| show_suggestions(&suggestions, &field, true));
        let (suggestions, field) = (card.clone(), entry.clone());
        focus.connect_leave(move |_| {
            // A click on a suggestion lands after focus leaves the field.
            let (suggestions, field) = (suggestions.clone(), field.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || {
                show_suggestions(&suggestions, &field, field.has_focus())
            });
        });
        entry.add_controller(focus);
        let suggestions = card.clone();
        entry.connect_changed(move |field| show_suggestions(&suggestions, field, field.has_focus()));
    }

    /// Asks `question` about the session shown and opens its answer under
    /// the question. False when nothing was asked.
    pub(super) fn ask_session_inline(&self, card: &InlineCard, question: &str) -> bool {
        let (Some(agent), Some(shell)) = (self.shown_chat_agent(), self.shell()) else {
            return false;
        };
        let Some(row) = agent.row() else {
            return false;
        };
        if self.session_hidden(&row.key()) {
            return false;
        }
        let scope = crate::models::OrchestratorScope {
            kind: "Session".into(),
            title: row.title(),
            reference: format!("{}:{}", row.source(), row.session_id()),
        };
        shell
            .skip
            .captured_session_keys
            .borrow_mut()
            .insert(scope.reference.clone(), vec![row.key()]);
        let context =
            crate::models::skip_session_page(row, &shell.pages.chat.thread.latest_entries(40)).text;
        self.ask_inline(card, InlineQuestion {
            question,
            subtitle: row.title(),
            scope,
            context,
            about: row.key(),
            thinking: "Looking at the session…",
        })
    }

    /// Drops an answer that belongs to another session than the one shown.
    pub(super) fn keep_session_ask_current(&self, card: &InlineCard) {
        let shown = self
            .shown_chat_agent()
            .and_then(|agent| agent.row().map(|row| row.key()));
        let stale = card
            .state
            .borrow()
            .as_ref()
            .is_some_and(|state| Some(&state.about) != shown.as_ref());
        if stale || !self.skip_enabled() {
            dismiss_inline(card);
        }
    }
}

fn show_suggestions(card: &InlineCard, field: &gtk::Entry, focused: bool) {
    let idle = card.state.borrow().is_none();
    card.suggestions
        .set_visible(focused && idle && field.text().trim().is_empty());
}
