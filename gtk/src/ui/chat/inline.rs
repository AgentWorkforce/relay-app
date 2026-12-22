//! Asking the Orchestrator about the open session answers in place, in a
//! card under the question; only Continue in Orchestrator leaves the page.
use super::ask::{InlineCard, InlineState, SESSION_SUGGESTIONS};
use agent_relay_desktop_core::contract::skip_panel::SkipAnswer;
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

    /// Connects the card's own buttons and the suggested questions.
    pub(super) fn connect_session_ask(&self, entry: &gtk::Entry, card: &InlineCard) {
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
        let shown = card.clone();
        card.close.connect_clicked(move |_| dismiss(&shown));
        let (app, shown) = (self.clone(), card.clone());
        card.more.connect_clicked(move |_| {
            let carried = shown.state.borrow().as_ref().and_then(|state| {
                (state.finished && !state.failed).then(|| {
                    (state.question.clone(), state.scope.clone(), state.answer.clone(), state.owner.clone())
                })
            });
            let Some((question, scope, answer, owner)) = carried else {
                return;
            };
            if app.carry_inline(&question, scope, &answer, &owner) {
                dismiss(&shown);
                app.go(Page::Home);
            }
        });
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
        if !self.skip_enabled() {
            return false;
        }
        if card.state.borrow().as_ref().is_some_and(|state| !state.finished) {
            return false;
        }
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
        let context =
            crate::models::skip_session_page(row, &shell.pages.chat.thread.latest_entries(40)).text;
        // Recorded as for any Orchestrator question, so the same owner and
        // hidden-session rules hold if the answer is carried over.
        shell
            .skip
            .captured_context
            .borrow_mut()
            .insert(scope.reference.clone(), context.clone());
        shell
            .skip
            .captured_session_keys
            .borrow_mut()
            .insert(scope.reference.clone(), vec![row.key()]);
        let title = row.title();
        let serial = card.state.borrow().as_ref().map_or(0, |state| state.serial) + 1;
        let cancellation = crate::bridge::LocalAssistantCancellation::default();
        *card.state.borrow_mut() = Some(InlineState {
            serial,
            question: question.to_string(),
            scope,
            owner: String::new(),
            row_key: row.key(),
            answer: String::new(),
            finished: false,
            failed: false,
            cancellation: cancellation.clone(),
        });
        card.title.set_text(question);
        card.subtitle.set_text(&title);
        card.body.set_text("Looking at the session…");
        card.body.add_css_class("dim-label");
        card.body.remove_css_class("error");
        clear(&card.actions);
        card.actions.set_visible(false);
        card.more.set_visible(false);
        card.suggestions.set_visible(false);
        card.root.set_visible(true);
        let shown = card.clone();
        let progress = move |_: &App, text: String| {
            let mut state = shown.state.borrow_mut();
            let Some(state) = state.as_mut().filter(|state| state.serial == serial && !state.finished) else {
                return;
            };
            state.answer = text.clone();
            shown.body.remove_css_class("dim-label");
            shown.body.set_text(&crate::models::skip_visible_text(&text));
        };
        let shown = card.clone();
        let done = move |app: &App, result: Result<SkipAnswer, String>| {
            let current = shown
                .state
                .borrow()
                .as_ref()
                .is_some_and(|state| state.serial == serial);
            if current {
                answered(app, &shown, result);
            }
        };
        match self.answer_inline(question, &title, &context, cancellation, progress, done) {
            Some(ask) => {
                if let Some(state) = card.state.borrow_mut().as_mut() {
                    state.owner = ask.owner;
                }
                true
            }
            None => {
                dismiss(card);
                false
            }
        }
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
            .is_some_and(|state| Some(&state.row_key) != shown.as_ref());
        if stale || !self.skip_enabled() {
            dismiss(card);
        }
    }
}

fn answered(app: &App, card: &InlineCard, result: Result<SkipAnswer, String>) {
    let mut state = card.state.borrow_mut();
    let Some(state) = state.as_mut() else {
        return;
    };
    state.finished = true;
    card.body.remove_css_class("dim-label");
    match result {
        Ok(answer) => {
            state.answer = answer.message.clone();
            card.body.set_text(&crate::models::skip_visible_text(&answer.message));
            for action in answer.actions {
                let label = crate::models::skip_action_label(&action, |_| None);
                let app = app.clone();
                card.actions.append(&widgets::button(&label, &["session-ask-action"], move || {
                    app.perform_skip_action(&action);
                }));
            }
            card.actions.set_visible(card.actions.first_child().is_some());
            card.more.set_visible(true);
        }
        Err(message) => {
            state.failed = true;
            card.body.add_css_class("error");
            card.body.set_text(&message);
        }
    }
}

fn dismiss(card: &InlineCard) {
    if let Some(state) = card.state.borrow_mut().take() {
        state.cancellation.cancel();
    }
    card.root.set_visible(false);
    clear(&card.actions);
}

fn show_suggestions(card: &InlineCard, field: &gtk::Entry, focused: bool) {
    let idle = card.state.borrow().is_none();
    card.suggestions
        .set_visible(focused && idle && field.text().trim().is_empty());
}
