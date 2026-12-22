//! The compact, bounded context question above a session's conversation.
use super::*;

pub(super) struct SessionAsk {
    pub entry: gtk::Entry,
    pub root: widgets::Column,
    pub card: InlineCard,
}

/// The answer to a question asked here, under the question: its title and
/// the session, the answer, its actions, Continue in Orchestrator and ×.
#[derive(Clone)]
pub(super) struct InlineCard {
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
pub(super) struct InlineState {
    pub serial: u64,
    pub question: String,
    pub scope: crate::models::OrchestratorScope,
    pub owner: String,
    /// The session asked about (`Row::key`).
    pub row_key: String,
    pub answer: String,
    pub finished: bool,
    pub failed: bool,
    pub cancellation: crate::bridge::LocalAssistantCancellation,
}

pub(super) const SESSION_SUGGESTIONS: [&str; 2] =
    ["Summarise this session", "What else is related to this?"];

impl InlineCard {
    fn build() -> Self {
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

impl SessionAsk {
    pub fn build() -> Self {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("Ask the Orchestrator about this session…"));
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        entry.add_css_class("session-details-ask-entry");
        widgets::name(&entry, "Ask the Orchestrator about this session");
        let bar = hbox(8, &["session-details-ask"]);
        bar.append(&widgets::art::brand(16));
        bar.append(&entry);
        let key = gtk::Button::with_label("/");
        key.add_css_class("session-details-ask-key");
        widgets::name(&key, "Focus Ask the Orchestrator");
        let field = entry.clone();
        key.connect_clicked(move |_| {
            field.grab_focus();
        });
        bar.append(&key);
        let send = widgets::icon_button(
            "go-up-symbolic",
            "Ask the Orchestrator",
            &["flat", "session-details-ask-send"],
            || {},
        );
        send.set_sensitive(false);
        let button = send.clone();
        entry.connect_changed(move |field| button.set_sensitive(!field.text().trim().is_empty()));
        let field = entry.clone();
        send.connect_clicked(move |_| field.emit_activate());
        bar.append(&send);
        let focus = gtk::EventControllerFocus::new();
        let (focused, shortcut) = (bar.clone(), key.clone());
        focus.connect_enter(move |_| {
            focused.add_css_class("focused");
            shortcut.set_visible(false);
        });
        let (focused, shortcut) = (bar.clone(), key);
        focus.connect_leave(move |_| {
            focused.remove_css_class("focused");
            shortcut.set_visible(true);
        });
        entry.add_controller(focus);
        let outer = vbox(0, &[]);
        super::super::zoom::margins(&outer, 40, 32, 24, 32);
        outer.append(&bar);
        let card = InlineCard::build();
        card.suggestions.set_margin_top(8);
        card.root.set_margin_top(8);
        outer.append(&card.suggestions);
        outer.append(&card.root);
        let root = widgets::Column::new(824, &outer);
        root.set_fill(true);
        root.set_halign(gtk::Align::Center);
        root.set_hexpand(true);
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
        let field = entry.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("slash"),
            Some(gtk::CallbackAction::new(move |_, _| {
                field.grab_focus();
                glib::Propagation::Stop
            })),
        ));
        root.add_controller(shortcuts);
        Self { entry, root, card }
    }
}
