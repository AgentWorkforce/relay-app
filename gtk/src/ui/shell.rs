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
mod upgrade_notice;

/// The shell's widgets that change after it is built.
pub struct Shell {
    /// The window's content: the workspace (`root`).
    pub frame: gtk::Box,
    /// The workspace: header, pages and status bar.
    pub root: gtk::Box,
    pub sessions_button: gtk::Button,
    /// The title bar's breadcrumbs: a muted parent, a chevron, and the
    /// current place, or the open session's editable title.
    pub breadcrumbs: gtk::Box,
    pub breadcrumb_parent: gtk::Button,
    breadcrumb_separator: gtk::Widget,
    /// The current place's crumb.
    pub header_title: gtk::Label,
    /// Holds the open session's editable title (Sessions › title).
    pub breadcrumb_session: gtk::Box,
    pub header: gtk::Box,
    navigation: history::Navigation,
    pub header_search: gtk::Box,
    /// The title bar's sidebar-coloured part, and the rule under each part.
    pub header_side: gtk::Box,
    header_rule_side: gtk::Box,
    pub header_rule: gtk::Separator,
    /// "+ New session" at the right of the title bar.
    pub new_session: super::new_session::NewSessionHeader,
    /// The open Ctrl+K command menu.
    pub command_menu: RefCell<Option<gtk::Window>>,
    /// The open New message dialog.
    pub message_dialog: RefCell<Option<gtk::Window>>,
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
    pub upgrade_notice: gtk::Box,
    /// The notice's title and message, set for its reason.
    pub upgrade_text: (gtk::Label, gtk::Label),
    pub settings: SettingsPage,
    pub pages: Pages,
    /// Skip's conversation, at the head of Home.
    pub skip: super::skip_panel::SkipPanel,
    pub home: super::home::HomePage,
    /// The Orchestrator's Running now panel (spec Part B §3.3).
    pub running_now: super::running_now::RunningNow,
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
        // Two tones (spec Part A §2.2): the sidebar runs up through the
        // title bar's left part; the rest is the main surface.
        let header_side = hbox(0, &["header-side"]);
        super::zoom::size(&header_side, 272, -1);
        // The navigation's spacer expands within the 272 points only; left
        // to propagate, it would widen this part to share the title bar.
        header_side.set_hexpand(false);
        header_side.append(&navigation.root);
        header.append(&header_side);
        let breadcrumbs = hbox(6, &["breadcrumbs"]);
        breadcrumbs.set_valign(gtk::Align::Center);
        breadcrumbs.set_hexpand(true);
        let breadcrumb_parent = gtk::Button::with_label("");
        breadcrumb_parent.add_css_class("flat");
        breadcrumb_parent.add_css_class("crumb-parent");
        widgets::action_cursor(&breadcrumb_parent);
        breadcrumb_parent.set_valign(gtk::Align::Center);
        let up = app.on(App::open_breadcrumb_parent);
        breadcrumb_parent.connect_clicked(move |_| up());
        breadcrumbs.append(&breadcrumb_parent);
        let breadcrumb_separator = widgets::icon("pan-end-symbolic", 14);
        breadcrumb_separator.add_css_class("crumb-separator");
        breadcrumbs.append(&breadcrumb_separator);
        let header_title = text("", &["header-title"]).ellipsized();
        header_title.set_valign(gtk::Align::Center);
        header_title.set_visible(false);
        breadcrumbs.append(&header_title);
        let breadcrumb_session = hbox(0, &[]);
        breadcrumb_session.set_valign(gtk::Align::Center);
        breadcrumb_session.set_hexpand(true);
        breadcrumbs.append(&breadcrumb_session);
        header.append(&breadcrumbs);
        let header_search = hbox(0, &[]);
        header_search.set_hexpand(true);
        header_search.set_valign(gtk::Align::Center);
        header.append(&header_search);
        let new_session = super::new_session::NewSessionHeader::build(app);
        header.append(&new_session.notice);
        header.append(&new_session.button);
        // Settings' left panel starts with Back to app; it is put back at the
        // top of the rows each time Settings draws them.
        let back_home = app.on(|app| app.open_section(Section::Mine));
        let settings_back = widgets::sidebar_row(
            crate::models::SIDEBAR_BACK_TO_APP,
            widgets::RowExtras {
                icon: Some("go-previous-symbolic"),
                ..Default::default()
            },
            back_home,
        );
        super::zoom::margins(&settings_back, 0, 0, 8, 0);
        let account_button = gtk::Button::new();
        account_button.add_css_class("flat");
        account_button.add_css_class("header-account");
        super::zoom::size(&account_button, -1, 34);
        account_button.set_valign(gtk::Align::Center);
        widgets::action_cursor(&account_button);
        let menu = app.on(App::show_account_menu);
        account_button.connect_clicked(move |_| menu());

        // Only the main part has a hairline, and the Orchestrator's has none.
        let header_rule_row = hbox(0, &[]);
        let header_rule_side = hbox(0, &["header-rule-side"]);
        super::zoom::size(&header_rule_side, 272, 1);
        header_rule_row.append(&header_rule_side);
        let header_rule = gtk::Separator::new(gtk::Orientation::Horizontal);
        header_rule.set_hexpand(true);
        header_rule_row.append(&header_rule);
        root.prepend(&header_rule_row);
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
        let running_now = super::running_now::RunningNow::build(app, &home.root);
        page_stack.add_named(&running_now.frame, Some(Page::Home.stack_name()));
        let agent_chats = super::agent_chats::AgentChatsPanel::build();
        page_stack.add_named(&agent_chats.root, Some(Page::Sessions.stack_name()));
        app.connect_agent_chats(&agent_chats);
        let machine = super::machine_page::MachinePage::build();
        page_stack.add_named(&machine.root, Some(Page::Machine.stack_name()));
        let owner_inbox = super::owner_inbox::OwnerInboxPage::build(app);
        page_stack.add_named(&owner_inbox.root, Some(Page::OwnerInbox.stack_name()));
        app.connect_sessions_page(&pages.sessions, &root);
        app.connect_messages_page(&pages.messages);
        app.connect_chat_page(&pages.chat);
        // The editable session title is the title bar's last crumb.
        // Keeping it mapped also retains its one click-away observer.
        breadcrumb_session.append(&pages.sessions.transcript.title_group);
        pages.chat.controls.pane.add_overlay(&pages.sessions.transcript.hide_details);
        app.connect_session_ask_toggle(&pages.sessions.transcript.ask_toggle, &pages.chat);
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
        root.set_hexpand(true);
        let frame = hbox(0, &[]);
        frame.append(&root);
        Rc::new(Shell {
            frame,
            root,
            sessions_button,
            breadcrumbs,
            breadcrumb_parent,
            breadcrumb_separator: breadcrumb_separator.upcast(),
            header_title,
            breadcrumb_session,
            header,
            navigation,
            header_search,
            header_side,
            header_rule_side,
            header_rule,
            new_session,
            command_menu: RefCell::default(),
            message_dialog: RefCell::default(),
            settings_back,
            account_button,
            sidebar,
            sidebar_rows,
            topbar,
            topbar_separator,
            topbar_search: RefCell::new(None),
            page_error,
            page_stack,
            upgrade_notice,
            upgrade_text,
            settings,
            pages,
            skip,
            home,
            running_now,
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
            if state.page != page {
                // Each page's More starts collapsed again, as on the Mac.
                state
                    .settings_details_open
                    .retain(|key| !key.starts_with(crate::ui::settings_page::MORE_KEY_PREFIX));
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

    /// The shared header, settings navigation, page heading and notices.
    pub fn render_chrome(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = self.page();
        let section = page.section();
        shell.navigation.record(self);
        shell
            .settings_back
            .set_visible(section == Section::Settings);
        if let Some(search) = shell.header_search.first_child() {
            search.set_visible(false);
        }
        self.render_breadcrumbs();
        self.render_header_tones();
        self.render_new_session_button();
        self.render_sidebar();
        self.render_topbar();
        self.render_status_notices();
        self.render_account_button(&shell);
        self.render_skip_panel();
    }

    /// The title bar's breadcrumbs, as the Mac's `WorkspaceShell`: none on
    /// the Orchestrator, the place elsewhere, Sessions › the session's title
    /// while one is open, and Settings › the page in Settings.
    pub fn render_breadcrumbs(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = self.page();
        let session = page == Page::Chat && shell.pages.chat.local_session.get();
        let parent = match page {
            Page::Settings(_) => Some(crate::models::SIDEBAR_SETTINGS),
            _ if session => Some(crate::models::SIDEBAR_SESSIONS),
            _ => None,
        };
        let current = match page {
            // The Orchestrator names itself; the Inbox's search and filter
            // head its list (spec Part B §1.1).
            Page::Home | Page::OwnerInbox => String::new(),
            Page::Machine => self.shown_machine_name(),
            Page::Settings(pane) => pane.title().to_string(),
            _ if session => String::new(),
            _ => page.title().to_string(),
        };
        shell.breadcrumb_parent.set_label(parent.unwrap_or_default());
        shell.breadcrumb_parent.set_visible(parent.is_some());
        shell.breadcrumb_separator.set_visible(parent.is_some());
        shell.header_title.set_text(&current);
        shell.header_title.set_visible(!current.is_empty());
        shell.breadcrumb_session.set_visible(session);
    }

    /// A parent crumb: Sessions from a session, Settings' first page.
    fn open_breadcrumb_parent(&self) {
        match self.page() {
            Page::Settings(_) => self.go(Page::Settings(Pane::General)),
            _ => self.go(Page::Sessions),
        }
    }

    pub fn render_topbar(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = self.page();
        shell.header_search.set_visible(false); // Search lives above the table.
        // Settings owns one heading in its centered content column, and the
        // Inbox starts with its list, as on the Mac.
        let headed = !matches!(
            page,
            Page::Home
                | Page::Sessions
                | Page::Machine
                | Page::Chat
                | Page::Settings(_)
                | Page::OwnerInbox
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
        self.agents_topbar(&shell, page, &actions);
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

    /// The notices the status asks for: signing in again, upgrades and
    /// problems.
    /// The title bar's two tones follow the sidebar: hidden, its controls
    /// sit on the main surface. The Orchestrator's has no hairline.
    pub fn render_header_tones(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let side = shell.sidebar.is_visible();
        if side {
            shell.header_side.remove_css_class("sidebar-hidden");
        } else {
            shell.header_side.add_css_class("sidebar-hidden");
        }
        shell.header_rule_side.set_visible(side);
        shell
            .header_rule
            .set_opacity(if self.page() == Page::Home { 0.0 } else { 1.0 });
    }

    pub fn render_status_notices(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        self.render_notices(&shell);
    }
}
