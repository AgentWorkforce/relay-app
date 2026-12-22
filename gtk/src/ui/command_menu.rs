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
        // In Settings, the menu finds settings (spec Part A §5.2).
        let finds_settings = matches!(self.page(), Page::Settings(_));
        let frame = MenuFrame::build(self.window(), finds_settings);
        let menu = Rc::new(MenuList {
            list: frame.list.clone(),
            items: RefCell::default(),
            highlighted: Cell::new(0),
            sessions: self.command_menu_sessions(),
            finds_settings,
            app: self.downgrade(),
            window: frame.window.downgrade(),
        });
        menu.render("");
        let typed = menu.clone();
        frame.entry.connect_changed(move |entry| typed.render(&entry.text()));
        let activated = menu.clone();
        frame.entry.connect_activate(move |_| activated.choose_highlighted());
        frame.window.add_controller(menu_keys(&menu));
        let weak = self.downgrade();
        frame.window.connect_close_request(move |_| {
            if let Some(shell) = weak.upgrade().and_then(|app| app.shell()) {
                shell.command_menu.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        *shell.command_menu.borrow_mut() = Some(frame.window.clone());
        frame.window.present();
        frame.entry.grab_focus();
    }

    fn choose_command_menu_item(&self, item: &CommandMenuItem) {
        match item {
            CommandMenuItem::Orchestrator => self.go(Page::Home),
            CommandMenuItem::Inbox => self.go(Page::OwnerInbox),
            CommandMenuItem::Sessions => self.go(Page::Sessions),
            CommandMenuItem::NewSession => self.open_new_session(),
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

/// The menu's window: the search field, the list and the footer.
struct MenuFrame {
    window: gtk::Window,
    entry: gtk::Entry,
    list: gtk::Box,
}

impl MenuFrame {
    fn build(parent: &gtk::Window, finds_settings: bool) -> Self {
        let window = gtk::Window::builder()
            .modal(true)
            .transient_for(parent)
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
        Self { window, entry, list }
    }
}

/// The listed items, the highlighted one, and what they are drawn from.
struct MenuList {
    list: gtk::Box,
    items: RefCell<Vec<gtk::Button>>,
    highlighted: Cell<usize>,
    sessions: Vec<CommandMenuSession>,
    finds_settings: bool,
    app: super::app::WeakApp,
    window: glib::WeakRef<gtk::Window>,
}

impl MenuList {
    /// Lists the groups for `query`, the first item highlighted.
    fn render(&self, query: &str) {
        let Some(app) = self.app.upgrade() else { return };
        clear(&self.list);
        self.items.borrow_mut().clear();
        self.highlighted.set(0);
        let groups = if self.finds_settings {
            command_menu_setting_groups(query)
        } else {
            command_menu_groups(query, &self.sessions, app.skip_enabled(), 8)
        };
        for group in groups {
            let title = text(group.title, &["command-menu-group"]);
            title.set_xalign(0.0);
            self.list.append(&title);
            for item in group.items {
                let button = item_button(&app, &self.window, item);
                self.list.append(&button);
                self.items.borrow_mut().push(button);
            }
        }
        self.paint();
    }

    fn paint(&self) {
        for (index, button) in self.items.borrow().iter().enumerate() {
            if index == self.highlighted.get() {
                button.add_css_class("command-menu-highlighted");
            } else {
                button.remove_css_class("command-menu-highlighted");
            }
        }
    }

    /// Moves the highlight by `offset`, within the list.
    fn step(&self, offset: isize) {
        let count = self.items.borrow().len();
        if count == 0 {
            return;
        }
        let next = self.highlighted.get().saturating_add_signed(offset).min(count - 1);
        self.highlighted.set(next);
        self.paint();
    }

    fn choose_highlighted(&self) {
        let button = self.items.borrow().get(self.highlighted.get()).cloned();
        if let Some(button) = button {
            button.emit_clicked();
        }
    }
}

/// An item's row: its icon, label and hint. Choosing it closes the menu.
fn item_button(app: &App, menu: &glib::WeakRef<gtk::Window>, item: CommandMenuItem) -> gtk::Button {
    let row = hbox(10, &[]);
    row.append(&widgets::icon(item_icon(&item), 16));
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
    let (weak, menu) = (app.downgrade(), menu.clone());
    button.connect_clicked(move |_| {
        if let Some(window) = menu.upgrade() {
            window.close();
        }
        if let Some(app) = weak.upgrade() {
            app.choose_command_menu_item(&item);
        }
    });
    button
}

fn item_icon(item: &CommandMenuItem) -> &'static str {
    match item {
        CommandMenuItem::Inbox => "mail-unread-symbolic",
        CommandMenuItem::Sessions => "view-list-symbolic",
        CommandMenuItem::NewSession => "list-add-symbolic",
        CommandMenuItem::Session(_) => "utilities-terminal-symbolic",
        CommandMenuItem::Setting(..) => "emblem-system-symbolic",
        CommandMenuItem::Orchestrator | CommandMenuItem::Ask(_) => {
            "point.3.connected.trianglepath.dotted"
        }
    }
}

/// Up and Down move the highlight; Escape closes the menu.
fn menu_keys(menu: &Rc<MenuList>) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let menu = menu.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        match key {
            gtk::gdk::Key::Escape => {
                if let Some(window) = menu.window.upgrade() {
                    window.close();
                }
            }
            gtk::gdk::Key::Down => menu.step(1),
            gtk::gdk::Key::Up => menu.step(-1),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    keys
}
