//! The New message dialog (desktop design Part B §4), as the Mac's
//! MessageSheet: pick an agent on the relay first, then write to it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_relay_node::relay::contract::directory::SendParams;
use agent_relay_node::relay::contract::method;
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;

use super::app::App;
use super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use crate::models::{
    message_pick_found, message_pick_name, message_pick_no_match, message_pick_options,
    message_pick_placeholder, message_pick_remove, message_pick_sent, recipient_params,
    MessagePickOption, MESSAGE_PICK_CLOSE, MESSAGE_PICK_HINT, MESSAGE_PICK_ON_RELAY,
    MESSAGE_PICK_QUEUE, MESSAGE_PICK_SEARCH, MESSAGE_PICK_SEND, MESSAGE_PICK_TITLE, MESSAGE_PICK_TO,
};

/// The dialog's parts the pick and the send redraw.
struct Dialog {
    window: gtk::Window,
    search: gtk::Entry,
    chip: gtk::Box,
    chip_label: gtk::Label,
    chip_place: gtk::Label,
    chip_remove: gtk::Button,
    list_box: gtk::Box,
    list: gtk::Box,
    write: gtk::Box,
    message: gtk::TextView,
    placeholder: gtk::Label,
    error: gtk::Label,
    hint: gtk::Label,
    send: gtk::Button,
    picked: RefCell<Option<MessagePickOption>>,
    options: RefCell<Vec<(MessagePickOption, gtk::Button)>>,
    highlighted: Cell<usize>,
    sending: Cell<bool>,
}

impl Dialog {
    fn body(&self) -> String {
        let buffer = self.message.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .trim()
            .to_string()
    }

    fn paint(&self) {
        for (index, (_, button)) in self.options.borrow().iter().enumerate() {
            if index == self.highlighted.get() {
                button.add_css_class("message-pick-highlighted");
            } else {
                button.remove_css_class("message-pick-highlighted");
            }
        }
    }

    /// Moves the highlight by `offset`, within the listed agents.
    fn step(&self, offset: isize) {
        let count = self.options.borrow().len();
        if count == 0 {
            return;
        }
        self.highlighted
            .set(self.highlighted.get().saturating_add_signed(offset).min(count - 1));
        self.paint();
    }

    fn refresh_send(&self) {
        let body = self.body();
        self.placeholder.set_visible(body.is_empty());
        self.send
            .set_sensitive(!body.is_empty() && self.picked.borrow().is_some() && !self.sending.get());
    }
}

impl App {
    /// Opens the New message dialog, empty: Ctrl+N and the app's menu.
    pub fn open_message_dialog(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if let Some(window) = shell.message_dialog.borrow().as_ref() {
            window.present();
            return;
        }
        let window = gtk::Window::builder()
            .title(MESSAGE_PICK_TITLE)
            .modal(true)
            .transient_for(self.window())
            .destroy_with_parent(true)
            .default_width(520)
            .resizable(false)
            .build();
        window.add_css_class("message-pick");
        let root = vbox(0, &[]);
        window.set_child(Some(&root));

        let head = hbox(8, &["new-session-head"]);
        let title = text(MESSAGE_PICK_TITLE, &["new-session-title"]);
        title.set_hexpand(true);
        title.set_xalign(0.0);
        head.append(&title);
        let closing = window.downgrade();
        head.append(&widgets::icon_button("window-close-symbolic", MESSAGE_PICK_CLOSE, &["flat"], move || {
            if let Some(window) = closing.upgrade() {
                window.close();
            }
        }));
        root.append(&head);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let to = hbox(10, &["message-pick-to"]);
        to.append(&text(MESSAGE_PICK_TO, &["secondary"]));
        let search = gtk::Entry::new();
        search.set_widget_name("message-pick-search");
        search.set_placeholder_text(Some(MESSAGE_PICK_SEARCH));
        search.set_hexpand(true);
        search.add_css_class("flat");
        to.append(&search);
        let chip = hbox(6, &["message-pick-chip"]);
        chip.set_visible(false);
        let chip_label = text("", &["message-pick-chip-name"]).ellipsized();
        let chip_place = text("", &["secondary", "caption"]).ellipsized();
        let chip_remove = gtk::Button::new();
        chip_remove.add_css_class("flat");
        chip_remove.set_widget_name("message-pick-remove");
        chip_remove.set_child(Some(&widgets::icon("window-close-symbolic", 10)));
        chip.append(&chip_label);
        chip.append(&chip_place);
        chip.append(&chip_remove);
        to.append(&chip);
        root.append(&to);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let list_box = vbox(0, &["message-pick-list"]);
        let list = vbox(0, &[]);
        list.set_widget_name("message-pick-list");
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(320)
            .child(&list)
            .build();
        list_box.append(&scroll);
        root.append(&list_box);

        let write = vbox(0, &[]);
        write.set_visible(false);
        let message = gtk::TextView::new();
        message.set_widget_name("message-pick-message");
        message.add_css_class("new-session-prompt");
        message.set_wrap_mode(gtk::WrapMode::WordChar);
        message.set_size_request(-1, 140);
        let placeholder = text("", &["new-session-placeholder"]);
        placeholder.set_halign(gtk::Align::Start);
        placeholder.set_valign(gtk::Align::Start);
        placeholder.set_can_target(false);
        let field = gtk::Overlay::new();
        field.set_child(Some(&message));
        field.add_overlay(&placeholder);
        write.append(&field);
        let error = text("", &["new-session-error", "danger"]).wrapped();
        error.set_xalign(0.0);
        error.set_visible(false);
        write.append(&error);
        let foot = hbox(10, &["message-pick-foot"]);
        let hint = text("", &["caption", "dim-label"]).ellipsized();
        hint.set_hexpand(true);
        hint.set_xalign(0.0);
        foot.append(&hint);
        foot.append(&text(MESSAGE_PICK_HINT, &["caption", "dim-label"]));
        let send = gtk::Button::new();
        send.set_widget_name("message-pick-send");
        send.add_css_class("new-session-send");
        send.set_child(Some(&widgets::icon("go-up-symbolic", 16)));
        send.set_tooltip_text(Some(MESSAGE_PICK_SEND));
        widgets::name(&send, MESSAGE_PICK_SEND);
        foot.append(&send);
        write.append(&foot);
        root.append(&write);

        let dialog = Rc::new(Dialog {
            window: window.clone(),
            search: search.clone(),
            chip,
            chip_label,
            chip_place,
            chip_remove: chip_remove.clone(),
            list_box,
            list,
            write,
            message: message.clone(),
            placeholder,
            error,
            hint,
            send: send.clone(),
            picked: RefCell::default(),
            options: RefCell::default(),
            highlighted: Cell::new(0),
            sending: Cell::new(false),
        });

        self.render_message_pick(&dialog);
        let weak = self.downgrade();
        let typed = dialog.clone();
        search.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.render_message_pick(&typed);
            }
        });
        let weak = self.downgrade();
        let chosen = dialog.clone();
        search.connect_activate(move |entry| {
            if let Some(app) = weak.upgrade() {
                app.choose_message_recipient(&chosen, &entry.text());
            }
        });
        let weak = self.downgrade();
        let removing = dialog.clone();
        chip_remove.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.pick_message_recipient(&removing, None);
            }
        });
        let changed = dialog.clone();
        message.buffer().connect_changed(move |_| {
            changed.error.set_visible(false);
            changed.refresh_send();
        });
        let weak = self.downgrade();
        let sending = dialog.clone();
        send.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.send_message_dialog(&sending);
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let keyed = Rc::downgrade(&dialog);
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, modifiers| match (keyed.upgrade(), weak.upgrade()) {
            (Some(dialog), Some(app)) => app.message_dialog_key(&dialog, key, modifiers),
            _ => glib::Propagation::Proceed,
        });
        window.add_controller(keys);
        let weak = self.downgrade();
        window.connect_close_request(move |_| {
            if let Some(shell) = weak.upgrade().and_then(|app| app.shell()) {
                shell.message_dialog.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        *shell.message_dialog.borrow_mut() = Some(window.clone());
        window.present();
        search.grab_focus();
    }

    /// Return in the search: the highlighted agent, or else what was typed.
    fn choose_message_recipient(&self, dialog: &Rc<Dialog>, typed: &str) {
        let option = dialog
            .options
            .borrow()
            .get(dialog.highlighted.get())
            .map(|(option, _)| option.clone());
        if let Some(option) = option.or_else(|| typed_recipient(typed)) {
            self.pick_message_recipient(dialog, Some(option));
        }
    }

    /// The dialog's keys: Escape closes, Up and Down move through the
    /// agents, Ctrl+Return sends, Backspace in an empty message unpicks.
    fn message_dialog_key(
        &self,
        dialog: &Rc<Dialog>,
        key: gdk::Key,
        modifiers: gdk::ModifierType,
    ) -> glib::Propagation {
        let picking = dialog.picked.borrow().is_none();
        let sends = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        match key {
            gdk::Key::Escape => dialog.window.close(),
            gdk::Key::Down if picking => dialog.step(1),
            gdk::Key::Up if picking => dialog.step(-1),
            gdk::Key::Return | gdk::Key::KP_Enter if !picking && sends => {
                if dialog.send.is_sensitive() {
                    self.send_message_dialog(dialog);
                }
            }
            gdk::Key::BackSpace if !picking && dialog.body().is_empty() && dialog.message.has_focus() => {
                self.pick_message_recipient(dialog, None);
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Lists the agents on the relay that match the search.
    fn render_message_pick(&self, dialog: &Rc<Dialog>) {
        let query = dialog.search.text().to_string();
        let options = self.with_state(|state| message_pick_options(&state.roster, &query));
        clear(&dialog.list);
        dialog.options.borrow_mut().clear();
        dialog.highlighted.set(0);
        let label = if query.trim().is_empty() {
            MESSAGE_PICK_ON_RELAY.to_string()
        } else {
            message_pick_found(options.len())
        };
        let section = text(&label, &["caption", "dim-label", "message-pick-section"]);
        section.set_xalign(0.0);
        dialog.list.append(&section);
        if options.is_empty() && !query.trim().is_empty() {
            let none = text(&message_pick_no_match(query.trim()), &["secondary", "message-pick-section"]).wrapped();
            none.set_xalign(0.0);
            dialog.list.append(&none);
        }
        for option in options {
            let row = hbox(12, &[]);
            row.append(&widgets::icon("utilities-terminal-symbolic", 16));
            let names = vbox(0, &[]);
            names.set_hexpand(true);
            let name = text(&format!("@{}", option.name), &["message-pick-name"]).ellipsized();
            name.set_xalign(0.0);
            names.append(&name);
            if !option.title.is_empty() {
                let session = text(&option.title, &["secondary", "caption"]).ellipsized();
                session.set_xalign(0.0);
                names.append(&session);
            }
            row.append(&names);
            row.append(&text(&option.place, &["caption", "dim-label"]).ellipsized());
            let button = gtk::Button::new();
            button.add_css_class("flat");
            button.add_css_class("message-pick-option");
            button.set_child(Some(&row));
            widgets::name(&button, &format!("@{}", option.name));
            let (weak, picked, chosen) = (self.downgrade(), dialog.clone(), option.clone());
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.pick_message_recipient(&picked, Some(chosen.clone()));
                }
            });
            dialog.list.append(&button);
            dialog.options.borrow_mut().push((option, button));
        }
        dialog.paint();
    }

    /// Picks `option`, or with None goes back to searching.
    fn pick_message_recipient(&self, dialog: &Rc<Dialog>, option: Option<MessagePickOption>) {
        let picking = option.is_none();
        dialog.search.set_visible(picking);
        dialog.list_box.set_visible(picking);
        dialog.chip.set_visible(!picking);
        dialog.write.set_visible(!picking);
        if let Some(option) = &option {
            dialog.chip_label.set_text(&format!("@{}", option.name));
            dialog.chip_place.set_text(&option.place);
            dialog.chip_place.set_visible(option.shared);
            dialog
                .chip_remove
                .set_tooltip_text(Some(&message_pick_remove(&option.name)));
            widgets::name(&dialog.chip_remove, &message_pick_remove(&option.name));
            dialog
                .placeholder
                .set_text(&message_pick_placeholder(&option.name));
            dialog.hint.set_text(&option.hint());
            dialog.send.set_tooltip_text(Some(if option.offline {
                MESSAGE_PICK_QUEUE
            } else {
                MESSAGE_PICK_SEND
            }));
        }
        *dialog.picked.borrow_mut() = option;
        dialog.error.set_visible(false);
        dialog.refresh_send();
        if picking {
            dialog.search.set_text("");
            self.render_message_pick(dialog);
            dialog.search.grab_focus();
        } else {
            dialog.message.grab_focus();
        }
    }

    fn send_message_dialog(&self, dialog: &Rc<Dialog>) {
        let Some(option) = dialog.picked.borrow().clone() else {
            return;
        };
        let body = dialog.body();
        if body.is_empty() || dialog.sending.get() {
            return;
        }
        dialog.sending.set(true);
        dialog.refresh_send();
        let recipient = recipient_params(&option.endpoint);
        let dialog = dialog.clone();
        self.view_call::<method::MessagesSend>(
            SendParams {
                to: recipient.to,
                address: recipient.address,
                text: body,
                reply_to: None,
                expect: None,
            },
            move |app, result| {
                dialog.sending.set(false);
                match result {
                    Ok(_) => {
                        dialog.window.close();
                        app.show_toast(&message_pick_sent(&option.name));
                    }
                    Err(error) => {
                        dialog.error.set_text(&error.message);
                        dialog.error.set_visible(true);
                        dialog.refresh_send();
                    }
                }
            },
        );
    }
}

/// A typed name or address that no listed agent matches is picked as it is.
fn typed_recipient(typed: &str) -> Option<MessagePickOption> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let endpoint = if typed.contains('@') { typed.to_string() } else { format!("@{typed}") };
    Some(MessagePickOption {
        name: message_pick_name(&endpoint),
        place: endpoint.clone(),
        endpoint,
        title: String::new(),
        provider: None,
        offline: false,
        shared: false,
    })
}
