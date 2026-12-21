//! The Ctrl+K command menu (desktop design Part A §2.7), as the Mac's
//! CommandMenuView: Go to, the sessions that match, and asking the
//! Orchestrator when nothing does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;
use gtk4::glib;

use super::app::App;
use super::state::{Page, Pane};
use super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use crate::models::{
    command_menu_groups, command_menu_setting_groups, CommandMenuItem, CommandMenuSession, COMMAND_MENU_FOOTER,
    COMMAND_MENU_OPEN, COMMAND_MENU_PLACEHOLDER, COMMAND_MENU_SETTINGS_PLACEHOLDER,
};

impl App {
    /// The sessions the menu jumps to, most recent first.
    fn command_menu_sessions(&self) -> Vec<CommandMenuSession> {
        let hidden = self.hidden_sessions();
        let mut rows = self.local_session_rows();
        rows.retain(|row| !hidden.contains(&row.key()));
        rows.sort_by_key(|row| std::cmp::Reverse(row.updated().unwrap_or(i64::MIN)));
        rows.into_iter()
            .map(|row| CommandMenuSession {
                id: row.key(),
                title: row.title(),
                hint: row.agent_name().map(|name| format!("@{name}")).unwrap_or_default(),
                source: row.source().to_string(),
            })
            .collect()
    }

    pub fn open_command_menu(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if let Some(window) = shell.command_menu.borrow().as_ref() {
            window.present();
            return;
        }
        let window = gtk::Window::builder()
            .modal(true)
            .transient_for(self.window())
            .destroy_with_parent(true)
            .decorated(false)
            .default_width(600)
            .resizable(false)
            .build();
        window.add_css_class("command-menu");
        let root = vbox(0, &[]);
        window.set_child(Some(&root));
        let head = hbox(12, &["command-menu-search"]);
        head.append(&widgets::icon("edit-find-symbolic", 16));
        let entry = gtk::Entry::new();
        entry.set_widget_name("command-menu-entry");
        // In Settings, the menu finds settings (spec Part A §5.2).
        let finds_settings = matches!(self.page(), Page::Settings(_));
        entry.set_placeholder_text(Some(if finds_settings {
            COMMAND_MENU_SETTINGS_PLACEHOLDER
        } else {
            COMMAND_MENU_PLACEHOLDER
        }));
        entry.set_hexpand(true);
        entry.add_css_class("flat");
        head.append(&entry);
        head.append(&text("↵", &["command-menu-kbd"]));
        root.append(&head);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let list = vbox(0, &["command-menu-list"]);
        list.set_widget_name("command-menu-list");
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(360)
            .child(&list)
            .build();
        root.append(&scroll);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let foot = hbox(8, &["command-menu-foot"]);
        let left = text(COMMAND_MENU_FOOTER, &["caption", "secondary"]);
        left.set_hexpand(true);
        left.set_xalign(0.0);
        foot.append(&left);
        foot.append(&text(COMMAND_MENU_OPEN, &["caption", "secondary"]));
        root.append(&foot);

        let sessions = Rc::new(self.command_menu_sessions());
        let items: Rc<RefCell<Vec<(CommandMenuItem, gtk::Button)>>> = Rc::default();
        let highlighted = Rc::new(Cell::new(0usize));
        let paint: Rc<dyn Fn()> = {
            let (items, highlighted) = (items.clone(), highlighted.clone());
            Rc::new(move || {
                for (index, (_, button)) in items.borrow().iter().enumerate() {
                    if index == highlighted.get() {
                        button.add_css_class("command-menu-highlighted");
                    } else {
                        button.remove_css_class("command-menu-highlighted");
                    }
                }
            })
        };
        let render: Rc<dyn Fn(&str)> = {
            let (list, items, highlighted, paint, sessions, weak, menu) = (
                list.clone(),
                items.clone(),
                highlighted.clone(),
                paint.clone(),
                sessions.clone(),
                self.downgrade(),
                window.downgrade(),
            );
            Rc::new(move |query: &str| {
                let Some(app) = weak.upgrade() else { return };
                clear(&list);
                items.borrow_mut().clear();
                highlighted.set(0);
                let groups = if finds_settings {
                    command_menu_setting_groups(query)
                } else {
                    command_menu_groups(query, &sessions, app.skip_enabled(), 8)
                };
                for group in groups {
                    let title = text(group.title, &["command-menu-group"]);
                    title.set_xalign(0.0);
                    list.append(&title);
                    for item in group.items {
                        let row = hbox(10, &[]);
                        let icon = match &item {
                            CommandMenuItem::Inbox => "mail-unread-symbolic",
                            CommandMenuItem::Sessions => "view-list-symbolic",
                            CommandMenuItem::Session(_) => "utilities-terminal-symbolic",
                            CommandMenuItem::Setting(..) => "emblem-system-symbolic",
                            CommandMenuItem::Orchestrator | CommandMenuItem::Ask(_) => {
                                "point.3.connected.trianglepath.dotted"
                            }
                        };
                        row.append(&widgets::icon(icon, 16));
                        let label = text(&item.label(), &[]).ellipsized();
                        label.set_hexpand(true);
                        label.set_xalign(0.0);
                        row.append(&label);
                        if !item.hint().is_empty() {
                            row.append(&text(item.hint(), &["secondary"]).ellipsized());
                        }
                        let button = gtk::Button::new();
                        button.add_css_class("flat");
                        button.add_css_class("command-menu-item");
                        button.set_child(Some(&row));
                        widgets::name(&button, &item.label());
                        let (weak, menu, chosen) = (app.downgrade(), menu.clone(), item.clone());
                        button.connect_clicked(move |_| {
                            if let Some(window) = menu.upgrade() {
                                window.close();
                            }
                            if let Some(app) = weak.upgrade() {
                                app.choose_command_menu_item(&chosen);
                            }
                        });
                        list.append(&button);
                        items.borrow_mut().push((item, button));
                    }
                }
                paint();
            })
        };
        render("");
        let typed = render.clone();
        entry.connect_changed(move |entry| typed(&entry.text()));
        let chosen_items = items.clone();
        let chosen_highlight = highlighted.clone();
        entry.connect_activate(move |_| {
            let button = chosen_items
                .borrow()
                .get(chosen_highlight.get())
                .map(|(_, button)| button.clone());
            if let Some(button) = button {
                button.emit_clicked();
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (key_window, key_items, key_highlight, key_paint) =
            (window.downgrade(), items.clone(), highlighted.clone(), paint.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            let count = key_items.borrow().len();
            match key {
                gtk::gdk::Key::Escape => {
                    if let Some(window) = key_window.upgrade() {
                        window.close();
                    }
                }
                gtk::gdk::Key::Down if count > 0 => {
                    key_highlight.set((key_highlight.get() + 1).min(count - 1));
                    key_paint();
                }
                gtk::gdk::Key::Up => {
                    key_highlight.set(key_highlight.get().saturating_sub(1));
                    key_paint();
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        window.add_controller(keys);
        let weak = self.downgrade();
        window.connect_close_request(move |_| {
            if let Some(shell) = weak.upgrade().and_then(|app| app.shell()) {
                shell.command_menu.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        *shell.command_menu.borrow_mut() = Some(window.clone());
        window.present();
        entry.grab_focus();
    }

    fn choose_command_menu_item(&self, item: &CommandMenuItem) {
        match item {
            CommandMenuItem::Orchestrator => self.go(Page::Home),
            CommandMenuItem::Inbox => self.go(Page::OwnerInbox),
            CommandMenuItem::Sessions => self.go(Page::Sessions),
            CommandMenuItem::Session(session) => {
                self.open_skip_session(Some(&session.id));
            }
            CommandMenuItem::Setting(_, page) => self.go(Page::Settings(match *page {
                "tools" => Pane::Tools,
                "relay" => Pane::Relay,
                "starting" => Pane::Starting,
                "sharing" => Pane::Sharing,
                "account" => Pane::Account,
                "about" => Pane::About,
                "diagnostics" => Pane::Diagnostics,
                _ => Pane::General,
            })),
            CommandMenuItem::Ask(question) => {
                self.go(Page::Home);
                let Some(shell) = self.shell() else {
                    return;
                };
                if !self.skip_enabled() || !shell.skip.entry.text().trim().is_empty() {
                    return;
                }
                shell.skip.entry.set_text(question);
                self.send_skip_message();
            }
        }
    }
}
