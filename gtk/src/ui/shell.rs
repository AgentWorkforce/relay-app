//! One global header with workspace, session search, and account menus,
//! over the left panel: Settings' panes in Settings, else Home, Sessions,
//! Your machines and Saved views (`navigation.rs`).

use super::app::App;
use super::pages::Pages;
use super::settings_page::SettingsPage;
use super::state::{Page, Pane, Section};
use super::widgets::{
    self, clear, hbox, section_title, sidebar_row, text, vbox, Dot, LabelStyle, RowExtras,
};
use crate::models::LocalSessionQuery;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

mod account;
mod history;
mod navigation;
mod notices;
mod providers;
mod status_bar;
use status_bar::status_bar;
mod upgrade_notice;

/// The shell's widgets that change after it is built.
pub struct Shell {
    /// The window's content: the workspace (`root`).
    pub frame: gtk::Box,
    /// The workspace: header, pages and status bar.
    pub root: gtk::Box,
    pub sessions_button: gtk::Button,
    /// Home's and a machine's title, in the header beside the brand.
    pub header_title: gtk::Label,
    pub header: gtk::Box,
    navigation: history::Navigation,
    pub header_search: gtk::Box,
    pub settings_back: gtk::Button,
    pub account_button: gtk::Button,
    pub sidebar: gtk::Box,
    pub sidebar_rows: gtk::Box,
    pub topbar: gtk::Box,
    pub topbar_separator: gtk::Separator,
    /// The top bar's search field and the page it searches.
    pub topbar_search: RefCell<Option<(gtk::SearchEntry, Page)>>,
    pub page_error: gtk::Label,
    pub page_stack: gtk::Stack,
    pub session_summary: gtk::Box,
    status_bar: gtk::Box,
    status_separator: gtk::Separator,
    pub upgrade_notice: gtk::Box,
    /// The notice's title and message, set for its reason.
    pub upgrade_text: (gtk::Label, gtk::Label),
    pub relay_count_dot: Dot,
    pub relay_count_text: gtk::Label,
    pub settings: SettingsPage,
    pub pages: Pages,
    /// Skip's conversation, at the head of Home.
    pub skip: super::skip_panel::SkipPanel,
    pub home: super::home::HomePage,
    pub machine: super::machine_page::MachinePage,
    /// Needs your input.
    pub owner_inbox: super::owner_inbox::OwnerInboxPage,
    /// Sessions: the agent chats beside the one to pick.
    pub agent_chats: super::agent_chats::AgentChatsPanel,
}

impl Shell {
    pub fn build(app: &App) -> Rc<Shell> {
        let root = vbox(0, &[]);
        let body = hbox(0, &[]);
        body.set_vexpand(true);
        root.append(&body);

        // Its 24-point gutters are CSS padding, so the band runs edge to edge.
        let header = hbox(6, &["global-header"]);
        let sessions_button = gtk::Button::new();
        sessions_button.add_css_class("flat");
        sessions_button.add_css_class("header-brand");
        sessions_button.set_cursor_from_name(Some("default"));
        sessions_button.set_child(Some(&widgets::header_brand()));
        super::zoom::size(&sessions_button, -1, 44);
        super::zoom::margins(&sessions_button, 0, 14, 0, 0);
        sessions_button.set_valign(gtk::Align::Center);
        widgets::name(&sessions_button, crate::models::SIDEBAR_HOME);
        let home = app.on(|app| app.go(Page::Home));
        sessions_button.connect_clicked(move |_| home());
        let navigation = history::Navigation::build(app);
        header.append(&navigation.root);
        let header_title = text("", &["header-title"]).ellipsized();
        header_title.set_valign(gtk::Align::Center);
        header_title.set_hexpand(true);
        header_title.set_visible(false);
        header.append(&header_title);
        let header_search = hbox(0, &[]);
        header_search.set_hexpand(true);
        header_search.set_valign(gtk::Align::Center);
        header.append(&header_search);
        let settings_back = super::session_open::back_to_sessions_button();
        let back_home = app.on(|app| app.open_section(Section::Mine));
        settings_back.connect_clicked(move |_| back_home());
        header.insert_child_after(&settings_back, Some(&navigation.root));
        let account_button = gtk::Button::new();
        account_button.add_css_class("flat");
        account_button.add_css_class("header-account");
        super::zoom::size(&account_button, -1, 34);
        account_button.set_valign(gtk::Align::Center);
        widgets::action_cursor(&account_button);
        let menu = app.on(App::show_account_menu);
        account_button.connect_clicked(move |_| menu());

        root.prepend(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.prepend(&header);

        let sidebar = vbox(0, &["sidebar"]);
        super::zoom::size(&sidebar, 272, -1);
        sidebar.set_hexpand(false);
        let sidebar_rows = vbox(2, &[]);
        widgets::pad(&sidebar_rows, 10, None, None);
        sidebar.append(&widgets::scrolled(&sidebar_rows));
        sidebar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let account_footer = hbox(10, &[]);
        widgets::pad(&account_footer, 4, Some(16), None);
        account_footer.append(&account_button);
        sidebar.append(&account_footer);
        body.append(&sidebar);

        let main = vbox(0, &[]);
        main.set_hexpand(true);
        let topbar = hbox(12, &["topbar"]);
        // 28 points, the Mac's, which lines the title up with the page below.
        widgets::pad(&topbar, 0, Some(28), None);
        main.append(&topbar);
        let topbar_separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        main.append(&topbar_separator);

        let page_stack = gtk::Stack::new();
        page_stack.set_transition_type(gtk::StackTransitionType::None);
        page_stack.set_vexpand(true);
        // Each page is as wide and as tall as it needs, not as the largest
        // page: a hidden page, such as Chat with its composer and details,
        // must not hold the window wider or taller than the page shown.
        page_stack.set_hhomogeneous(false);
        page_stack.set_vhomogeneous(false);
        let pages = Pages::build();
        for (name, page) in pages.named() {
            page_stack.add_named(&page, Some(name));
        }
        let skip = super::skip_panel::SkipPanel::build(app);
        let home = super::home::HomePage::build(app, &skip.root);
        page_stack.add_named(&home.root, Some(Page::Home.stack_name()));
        let agent_chats = super::agent_chats::AgentChatsPanel::build();
        page_stack.add_named(&agent_chats.root, Some(Page::Sessions.stack_name()));
        app.connect_agent_chats(&agent_chats);
        let machine = super::machine_page::MachinePage::build();
        page_stack.add_named(&machine.root, Some(Page::Machine.stack_name()));
        let owner_inbox = super::owner_inbox::OwnerInboxPage::build();
        page_stack.add_named(&owner_inbox.root, Some(Page::OwnerInbox.stack_name()));
        app.connect_sessions_page(&pages.sessions, &root);
        app.connect_messages_page(&pages.messages);
        app.connect_chat_page(&pages.chat);
        // The existing editable session title belongs in the page header.
        // Keeping it mapped also retains its one click-away observer.
        pages.chat.session_heading.append(&pages.sessions.transcript.title_group);
        pages.chat.controls.pane.add_overlay(&pages.sessions.transcript.hide_details);
        app.connect_agents_page(&pages.agents);
        // The selected session's controls sit in Chat's details panel.
        pages
            .chat
            .controls
            .root
            .append(&pages.sessions.transcript.sidebar);
        let settings = SettingsPage::build();
        page_stack.add_named(&settings.scroller, Some("settings"));
        main.append(&page_stack);
        body.append(&main);

        let (upgrade_notice, upgrade_text) = upgrade_notice::build(app);
        root.append(&upgrade_notice);

        let status_separator = gtk::Separator::new(gtk::Orientation::Horizontal);
        root.append(&status_separator);
        let (bar, relay_count_dot, relay_count_text) = status_bar(app);
        widgets::pad(&pages.sessions.count, 0, Some(8), None);
        let session_summary = hbox(4, &[]);
        session_summary.append(&pages.sessions.count);
        bar.prepend(&session_summary);
        let page_error = text("⚠ Needs attention", &["warn"]);
        page_error.set_visible(false);
        widgets::pad(&page_error, 0, Some(8), None);
        let error_click = gtk::GestureClick::new();
        let error_app = app.clone();
        let error_label = page_error.clone();
        error_click
            .connect_released(move |_, _, _, _| error_app.show_status_problems(&error_label));
        page_error.add_controller(error_click);
        main.insert_child_after(&page_error, Some(&topbar_separator));
        root.append(&bar);
        root.set_hexpand(true);
        let frame = hbox(0, &[]);
        frame.append(&root);
        Rc::new(Shell {
            frame,
            root,
            sessions_button,
            header_title,
            header,
            navigation,
            header_search,
            settings_back,
            account_button,
            sidebar,
            sidebar_rows,
            topbar,
            topbar_separator,
            topbar_search: RefCell::new(None),
            page_error,
            page_stack,
            session_summary,
            status_bar: bar,
            status_separator,
            upgrade_notice,
            upgrade_text,
            relay_count_dot,
            relay_count_text,
            settings,
            pages,
            skip,
            home,
            machine,
            owner_inbox,
            agent_chats,
        })
    }
}

/// Whether the keyboard focus is in `widget` or one of its children (a
/// search entry's text).
fn focused_within(widget: &impl IsA<gtk::Widget>) -> bool {
    widget
        .root()
        .and_then(|root| root.focus())
        .is_some_and(|focus| focus == *widget.as_ref() || focus.is_ancestor(widget))
}

impl App {
    // Navigation.

    pub fn open_section(&self, section: Section) {
        self.go(section.home());
    }

    /// Shows `page`.
    pub fn go(&self, page: Page) {
        let page = if page == Page::Home && !self.skip_enabled() {
            Page::Sessions
        } else {
            page
        };
        // SearchEntry debounces search-changed. Save its current text before
        // navigation destroys the entry and cancels that pending notification.
        let pending = self.shell().and_then(|shell| {
            shell
                .topbar_search
                .borrow()
                .as_ref()
                .map(|(entry, page)| (entry.text().to_string(), *page))
        });
        if let Some((query, searched)) = pending {
            if searched == Page::Sessions {
                self.update_state(|state| state.session_search = query);
            }
        }
        self.show_window();
        self.update_state(|state| {
            if state.page != page && page != Page::Settings(Pane::Diagnostics) {
                state.page_error = None;
            }
            state.page = page;
        });
        if !self.with_state(|state| state.connected()) || self.shell().is_none() {
            return;
        }
        self.render_chrome();
        self.render_page();
        self.skip_home_shown();
        self.refresh_page();
    }

    /// The machine page's machine, by name.
    fn shown_machine_name(&self) -> String {
        let id = self.with_state(|state| state.workspace.machine.clone());
        let machines = self.workspace_machines();
        id.map(|id| {
            machines
                .iter()
                .find(|machine| machine.id == id)
                .map(|machine| machine.name.clone())
                .unwrap_or(id)
        })
        .unwrap_or_default()
    }

    pub fn toggle_source(&self, source: &str) {
        let query = self.update_state(|state| {
            let query = LocalSessionQuery::new(&state.session_search);
            state.session_source = if query.value("harness") == Some(source) {
                None
            } else {
                Some(source.to_string())
            };
            query.setting(
                "harness",
                state.session_source.as_deref().unwrap_or_default(),
            )
        });
        self.set_session_search(&query);
        self.render_sidebar();
    }

    // Rendering.

    /// The shared header, settings navigation, page heading and status bar.
    pub fn render_chrome(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = self.page();
        let section = page.section();
        shell.status_bar.set_visible(section == Section::Settings);
        shell
            .status_separator
            .set_visible(section == Section::Settings);
        shell.navigation.record(self);
        shell
            .settings_back
            .set_visible(section == Section::Settings);
        // Home and a machine's page show their title where the search is.
        let titled = section != Section::Settings;
        if let Some(search) = shell.header_search.first_child() {
            search.set_visible(section != Section::Settings && !titled);
        }
        shell.header_title.set_visible(titled);
        if titled {
            let title = match page {
                Page::Machine => self.shown_machine_name(),
                _ => page.title().to_string(),
            };
            shell.header_title.set_text(&title);
        }
        self.render_sidebar();
        self.render_topbar();
        self.render_status_bar();
        self.render_account_button(&shell);
        self.render_skip_panel();
    }

    pub fn render_topbar(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = self.page();
        shell.header_search.set_visible(false); // Search lives above the table.
        // Settings owns one heading in its centered content column.
        let headed = !matches!(
            page,
            Page::Home | Page::Sessions | Page::Machine | Page::Chat | Page::Settings(_)
        );
        shell.topbar.set_visible(headed);
        shell.topbar_separator.set_visible(headed);
        // A status refresh must not take the search field from someone
        // typing; only the same page's search keeps it, since another page
        // has its own query.
        let typing = shell
            .topbar_search
            .borrow()
            .as_ref()
            .filter(|(entry, searched)| *searched == page && focused_within(entry))
            .map(|(entry, _)| (entry.text().to_string(), entry.position()));
        // Retired entries can still deliver a debounced search-changed signal.
        // Invalidate their identity before removing them from the widget tree.
        shell.topbar_search.borrow_mut().take();
        clear(&shell.topbar);
        let words = vbox(2, &[]);
        words.set_valign(gtk::Align::Center);
        words.set_hexpand(true);
        words.append(&text(page.title(), &["page-title"]));
        words.append(&providers::page_subtitle(page.subtitle()));
        shell.topbar.append(&words);
        let actions = hbox(8, &[]);
        actions.set_valign(gtk::Align::Center);
        let search = match page {
            Page::Sessions => {
                let search = shell.pages.sessions.search.clone();
                let query = self.with_state(|state| state.session_search.clone());
                if search.text().as_str() != query {
                    shell.pages.sessions.syncing_search.set(true);
                    search.set_text(&query);
                    shell.pages.sessions.syncing_search.set(false);
                }
                Some(search)
            }
            _ => None,
        };
        if page == Page::Agents {
            let controls = &shell.pages.agents.controls;
            if controls.parent().is_some() {
                controls.unparent();
            }
            actions.append(controls);
        }
        shell.topbar.append(&actions);
        if let (Some(search), Some((typed, caret))) = (&search, typing) {
            // The entry reports a change after a short delay: carry over
            // what it holds, not only what it has reported.
            search.set_text(&typed);
            search.grab_focus();
            search.set_position(caret);
        }
        *shell.topbar_search.borrow_mut() = search.map(|search| (search, page));
    }

    pub fn focus_search(&self) {
        if let Some(shell) = self.shell() {
            if let Some((search, page)) = shell.topbar_search.borrow().as_ref() {
                if *page == Page::Sessions {
                    shell.pages.sessions.open_search();
                }
                search.grab_focus();
            }
        }
    }

    pub(super) fn status_problems(&self) -> Vec<String> {
        self.with_state(super::state::State::status_problems)
    }

    pub fn show_status_problems(&self, _anchor: &impl IsA<gtk::Widget>) {
        if self.with_state(|state| state.request_failure.is_some()) {
            self.open_failed_request();
        } else if !self.status_problems().is_empty() {
            self.update_state(|state| state.selected_request = None);
            if let Some(shell) = self.shell() {
                shell.settings.scroller.vadjustment().set_value(0.0);
            }
            self.go(Page::Settings(Pane::Diagnostics));
        } else {
            self.open_section(Section::Mine);
        }
    }

    pub fn render_status_bar(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        self.render_notices(&shell);
        let on_relay = self.with_state(|state| {
            state
                .local_sessions
                .iter()
                .filter(|session| session.live && session.registration.is_some())
                .count()
        });
        shell
            .pages
            .sessions
            .count
            .set_text(&self.with_state(|state| state.local_session_count_text()));
        shell.relay_count_dot.set(
            Some(if on_relay > 0 {
                widgets::Color::Green
            } else {
                widgets::Color::Grey
            }),
            true,
        );
        shell
            .relay_count_text
            .set_text(&format!("Live Agents on Relay: {on_relay}"));
    }
}
