//! An Orchestrator question answered where it was asked, in a card under
//! the question: a session, or the Sessions table. The page stays put; only
//! Continue in Orchestrator goes to the Orchestrator, carrying the exchange.
use super::app::App;
use super::state::Page;
use super::widgets::{self, clear, hbox, vbox};
use agent_relay_desktop_core::contract::skip_panel::SkipAnswer;
use gtk::prelude::*;
use gtk4 as gtk;

/// The answer to a question asked here, under the question: its title and
/// the session, the answer, its actions, Continue in Orchestrator and ×.
#[derive(Clone)]
pub(in crate::ui) struct InlineCard {
    pub root: gtk::Box,
    pub title: gtk::Label,
    pub subtitle: gtk::Label,
    pub body: gtk::Label,
    pub actions: gtk::Box,
    pub more: gtk::Button,
    pub close: gtk::Button,
    /// Suggested questions, shown while the empty field has focus.
    pub suggestions: gtk::Box,
    pub state: std::rc::Rc<std::cell::RefCell<Option<InlineState>>>,
}

/// The question on show and its answer so far.
pub(in crate::ui) struct InlineState {
    pub serial: u64,
    pub question: String,
    pub scope: crate::models::OrchestratorScope,
    pub owner: String,
    /// What was asked about, such as a session's `Row::key`: an answer
    /// for something no longer shown is dropped.
    pub about: String,
    pub answer: String,
    pub finished: bool,
    pub failed: bool,
    pub cancellation: crate::bridge::LocalAssistantCancellation,
}

impl InlineCard {
    pub(in crate::ui) fn build() -> Self {
        let root = vbox(10, &["session-ask-card"]);
        root.set_visible(false);
        let head = hbox(8, &[]);
        let titles = vbox(2, &[]);
        titles.set_hexpand(true);
        let title = widgets::text("", &["session-ask-card-title"]);
        title.set_wrap(true);
        let subtitle = widgets::text("", &["session-ask-card-subtitle", "dim-label"]);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        titles.append(&title);
        titles.append(&subtitle);
        head.append(&titles);
        let close = widgets::icon_button("window-close-symbolic", "Dismiss answer", &["flat"], || {});
        close.set_valign(gtk::Align::Start);
        head.append(&close);
        root.append(&head);
        let body = widgets::text("", &["session-ask-card-body"]);
        body.set_wrap(true);
        body.set_selectable(true);
        root.append(&body);
        let actions = hbox(6, &[]);
        actions.set_visible(false);
        root.append(&actions);
        let more = gtk::Button::new();
        let label = hbox(4, &[]);
        label.append(&gtk::Label::new(Some("Continue in Orchestrator")));
        label.append(&widgets::icon("go-next-symbolic", 14));
        more.set_child(Some(&label));
        more.add_css_class("flat");
        more.add_css_class("session-ask-card-more");
        more.set_halign(gtk::Align::Start);
        widgets::name(&more, "Continue in Orchestrator");
        widgets::action_cursor(&more);
        more.set_visible(false);
        root.append(&more);
        let suggestions = hbox(6, &["session-ask-suggestions"]);
        suggestions.set_visible(false);
        Self {
            root,
            title,
            subtitle,
            body,
            actions,
            more,
            close,
            suggestions,
            state: Default::default(),
        }
    }
}


/// What one question is about.
pub(in crate::ui) struct InlineQuestion<'a> {
    pub question: &'a str,
    /// Under the question in the card, and the page title the Orchestrator
    /// is given: the session's title, or the Sessions filter.
    pub subtitle: String,
    pub scope: crate::models::OrchestratorScope,
    pub context: String,
    /// See [`InlineState::about`].
    pub about: String,
    /// What the card says while the Orchestrator thinks.
    pub thinking: &'static str,
}

impl App {
    /// Connects the card's × and Continue in Orchestrator.
    pub(in crate::ui) fn connect_inline_card(&self, card: &InlineCard) {
        let shown = card.clone();
        card.close.connect_clicked(move |_| dismiss_inline(&shown));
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
                dismiss_inline(&shown);
                app.go(Page::Home);
            }
        });
    }

    /// Asks `asked.question` and opens its answer in `card`. False when
    /// nothing was asked: the Orchestrator is off, or still answering.
    pub(in crate::ui) fn ask_inline(&self, card: &InlineCard, asked: InlineQuestion) -> bool {
        if !self.skip_enabled() || card.state.borrow().as_ref().is_some_and(|state| !state.finished) {
            return false;
        }
        if let Some(shell) = self.shell() {
            // Recorded as for any Orchestrator question, so the same owner
            // and hidden-session rules hold if the answer is carried over.
            shell
                .skip
                .captured_context
                .borrow_mut()
                .insert(asked.scope.reference.clone(), asked.context.clone());
        }
        let serial = card.state.borrow().as_ref().map_or(0, |state| state.serial) + 1;
        let cancellation = crate::bridge::LocalAssistantCancellation::default();
        *card.state.borrow_mut() = Some(InlineState {
            serial,
            question: asked.question.to_string(),
            scope: asked.scope,
            owner: String::new(),
            about: asked.about,
            answer: String::new(),
            finished: false,
            failed: false,
            cancellation: cancellation.clone(),
        });
        card.title.set_text(asked.question);
        card.subtitle.set_text(&asked.subtitle);
        card.body.set_text(asked.thinking);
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
            let current = shown.state.borrow().as_ref().is_some_and(|state| state.serial == serial);
            if current {
                answered(app, &shown, result);
            }
        };
        match self.answer_inline(asked.question, &asked.subtitle, &asked.context, cancellation, progress, done) {
            Some(ask) => {
                if let Some(state) = card.state.borrow_mut().as_mut() {
                    state.owner = ask.owner;
                }
                true
            }
            None => {
                dismiss_inline(card);
                false
            }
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

/// Closes the card and stops an answer still coming.
pub(in crate::ui) fn dismiss_inline(card: &InlineCard) {
    if let Some(state) = card.state.borrow_mut().take() {
        state.cancellation.cancel();
    }
    card.root.set_visible(false);
    clear(&card.actions);
}
