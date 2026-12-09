//! The compact, bounded context question above a session's conversation.
use super::*;

pub(super) struct SessionAsk {
    pub entry: gtk::Entry,
    pub root: widgets::Column,
}

impl SessionAsk {
    pub fn build() -> Self {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("Ask Skip about this session…"));
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        entry.add_css_class("session-details-ask-entry");
        widgets::name(&entry, "Ask Skip about this session");
        let bar = hbox(8, &["session-details-ask"]);
        bar.append(&widgets::art::brand(16));
        bar.append(&entry);
        let key = gtk::Button::with_label("/");
        key.add_css_class("session-details-ask-key");
        widgets::name(&key, "Focus Ask Skip");
        let field = entry.clone();
        key.connect_clicked(move |_| {
            field.grab_focus();
        });
        bar.append(&key);
        let send = widgets::icon_button(
            "go-up-symbolic",
            "Ask Skip",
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
        Self { entry, root }
    }
}
