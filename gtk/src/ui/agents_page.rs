//! The Agents page: each orchestrator with the agents it spawned and their
//! Relay tasks, or each task with the agents working it (`tasks.tree`). The
//! Mac's `AgentsPage.swift` is the reference; the outline itself is
//! [`crate::models::task_tree`].

use super::app::App;
use super::shell::Shell;
use super::state::Page;
use super::widgets::{self, avatar, clear, hbox, text, vbox, Color, Dot, LabelStyle};
use crate::models::task_tree::{
    self, PrTint, TaskTreeAccessory, TaskTreeGroup, TaskTreeGrouping, TaskTreeRow, TaskTreeRowKind,
};
use crate::models::{merge_local_sessions, LocalSessionRow};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::task_tree::TaskTreeAnswer;
use agent_relay_node::relay::contract::NoParams;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// How often the tree is read while the page shows, in poll ticks of 5 s.
pub const REFRESH_TICKS: u32 = 6;

/// The page's widgets and what it last read.
pub struct AgentsPage {
    pub root: gtk::Box,
    /// The grouping toggle, Refresh and "Updated …": the top bar's actions.
    pub controls: gtk::Box,
    by_agent: gtk::ToggleButton,
    by_task: gtk::ToggleButton,
    refresh: gtk::Button,
    updated: gtk::Label,
    hidden_note: gtk::Label,
    local_note: gtk::Label,
    body: gtk::Box,
    grouping: Cell<TaskTreeGrouping>,
    /// Groups opened or closed by hand, by id; others follow their default.
    expanded: RefCell<HashMap<String, bool>>,
    pub(super) tree: RefCell<Option<TaskTreeAnswer>>,
    pub(super) error: RefCell<Option<String>>,
    read_at_ms: Cell<Option<i64>>,
    loading: Cell<bool>,
}

impl AgentsPage {
    pub fn build() -> AgentsPage {
        let root = vbox(0, &["agents-page"]);
        root.set_vexpand(true);
        let controls = hbox(8, &[]);
        controls.set_valign(gtk::Align::Center);
        let updated = text("", &["secondary", "page-subtitle"]);
        controls.append(&updated);
        let toggle = hbox(0, &["linked"]);
        let by_agent = gtk::ToggleButton::with_label(TaskTreeGrouping::ByAgent.title());
        let by_task = gtk::ToggleButton::with_label(TaskTreeGrouping::ByTask.title());
        by_task.set_group(Some(&by_agent));
        by_agent.set_active(true);
        for button in [&by_agent, &by_task] {
            widgets::action_cursor(button);
            toggle.append(button);
        }
        controls.append(&toggle);
        let refresh = gtk::Button::new();
        refresh.set_child(Some(&widgets::icon("view-refresh-symbolic", 14)));
        refresh.set_tooltip_text(Some("Refresh"));
        widgets::name(&refresh, "Refresh");
        refresh.add_css_class("flat");
        widgets::action_cursor(&refresh);
        controls.append(&refresh);

        let content = vbox(2, &[]);
        widgets::pad(&content, 12, Some(24), Some(24));
        let local_note = text(task_tree::LOCAL_SOURCE_NOTE, &["secondary"]).wrapped();
        local_note.set_visible(false);
        widgets::pad(&local_note, 0, None, Some(8));
        content.append(&local_note);
        let hidden_note = text(task_tree::HIDDEN_AGENTS_NOTE, &["secondary"]).wrapped();
        hidden_note.set_visible(false);
        widgets::pad(&hidden_note, 0, None, Some(8));
        content.append(&hidden_note);
        let body = vbox(2, &[]);
        content.append(&body);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&content));
        root.append(&scroller);
        AgentsPage {
            root,
            controls,
            by_agent,
            by_task,
            refresh,
            updated,
            hidden_note,
            local_note,
            body,
            grouping: Cell::new(TaskTreeGrouping::ByAgent),
            expanded: RefCell::new(HashMap::new()),
            tree: RefCell::new(None),
            error: RefCell::new(None),
            read_at_ms: Cell::new(None),
            loading: Cell::new(false),
        }
    }
}

impl App {
    /// The header's Agents tab, beside the brand.
    pub(super) fn agents_tab(&self) -> gtk::Button {
        let tab = gtk::Button::with_label(Page::Agents.title());
        tab.add_css_class("flat");
        tab.add_css_class("header-tab");
        tab.set_valign(gtk::Align::Center);
        widgets::action_cursor(&tab);
        tab.set_tooltip_text(Some(Page::Agents.subtitle()));
        let agents = self.on(|app| app.go(Page::Agents));
        tab.connect_clicked(move |_| agents());
        tab
    }

    /// Shows the Agents tab outside Settings, selected on its page, where
    /// the sessions' grouping control has nothing to group. A stable build
    /// never shows the tab: the page is a beta feature (`agents-page`).
    pub(super) fn show_agents_tab(&self, shell: &Shell, outside_settings: bool) {
        let agents = self.page() == Page::Agents;
        shell
            .header_grouping
            .set_visible(outside_settings && !agents);
        shell
            .agents_tab
            .set_visible(outside_settings && crate::beta_features::enabled());
        widgets::toggle_class(&shell.agents_tab, "selected", agents);
    }

    /// Puts the page's grouping toggle, Refresh and "Updated …" in the top
    /// bar's actions while the Agents page shows.
    pub(super) fn agents_topbar(&self, shell: &Shell, page: Page, actions: &gtk::Box) {
        if page != Page::Agents {
            return;
        }
        let controls = &shell.pages.agents.controls;
        if controls.parent().is_some() {
            controls.unparent();
        }
        actions.append(controls);
    }

    pub(super) fn connect_agents_page(&self, page: &AgentsPage) {
        let stored = self
            .inner
            .prefs
            .borrow()
            .get(task_tree::GROUPING_PREFERENCE)
            .and_then(|value| value.as_str())
            .map(TaskTreeGrouping::from_name)
            .unwrap_or_default();
        page.grouping.set(stored);
        match stored {
            TaskTreeGrouping::ByAgent => page.by_agent.set_active(true),
            TaskTreeGrouping::ByTask => page.by_task.set_active(true),
        }
        for (button, grouping) in [
            (&page.by_agent, TaskTreeGrouping::ByAgent),
            (&page.by_task, TaskTreeGrouping::ByTask),
        ] {
            let weak = self.downgrade();
            button.connect_toggled(move |button| {
                if !button.is_active() {
                    return;
                }
                if let Some(app) = weak.upgrade() {
                    if let Some(shell) = app.shell() {
                        shell.pages.agents.grouping.set(grouping);
                    }
                    let _ = app.inner.prefs.borrow_mut().set(
                        task_tree::GROUPING_PREFERENCE,
                        serde_json::Value::from(grouping.as_str()),
                    );
                    app.render_agents();
                }
            });
        }
        let refresh = self.on(App::refresh_task_tree);
        page.refresh.connect_clicked(move |_| refresh());
    }

    /// Reads the tree; a core without `tasks.tree` shows the page as
    /// unavailable.
    pub fn refresh_task_tree(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if !self.bridge().offers(method::TasksTree::NAME) {
            *shell.pages.agents.tree.borrow_mut() = Some(TaskTreeAnswer::default());
            self.render_agents();
            return;
        }
        shell.pages.agents.loading.set(true);
        self.once::<method::TasksTree>(
            "tasks_tree",
            NoParams {},
            App::refresh_task_tree,
            |app, result| {
                let Some(shell) = app.shell() else {
                    return;
                };
                let page = &shell.pages.agents;
                page.loading.set(false);
                match result {
                    Ok(tree) => {
                        *page.tree.borrow_mut() = Some(tree);
                        *page.error.borrow_mut() = None;
                        page.read_at_ms.set(Some(now_ms()));
                    }
                    Err(error) => *page.error.borrow_mut() = Some(error.to_string()),
                }
                if app.page() == Page::Agents {
                    app.render_agents();
                }
            },
        );
        self.render_agents();
    }

    /// The page's poll: every 30 s while it shows.
    pub(super) fn agents_tick(&self, ticks: u32, visible: bool, page: Page) {
        if visible && page == Page::Agents && ticks.is_multiple_of(REFRESH_TICKS) {
            self.refresh_task_tree();
        }
    }

    pub fn render_agents(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.agents;
        let now = now_ms();
        page.updated
            .set_text(&task_tree::updated_label(page.read_at_ms.get(), now));
        page.refresh.set_sensitive(!page.loading.get());
        clear(&page.body);
        let tree = page.tree.borrow().clone();
        let error = page.error.borrow().clone();
        page.hidden_note
            .set_visible(tree.as_ref().is_some_and(task_tree::hides_agents));
        page.local_note
            .set_visible(tree.as_ref().is_some_and(task_tree::is_local));
        let Some(tree) = tree else {
            match error {
                Some(error) => self.agents_error(page, &error),
                None => page.body.append(&placeholder("Loading agent tasks…", None)),
            }
            return;
        };
        if let Some(error) = error {
            // A failed refresh keeps the last tree, and says so above it.
            page.body.append(&text(&error, &["warn"]).wrapped());
        }
        if let Some(notice) = task_tree::notice(&tree) {
            page.body
                .append(&placeholder(&notice.title, notice.detail.as_deref()));
            return;
        }
        for group in task_tree::groups(&tree, page.grouping.get(), now) {
            self.agents_group(page, &group);
        }
    }

    fn agents_error(&self, page: &AgentsPage, error: &str) {
        let holder = placeholder(error, None);
        let retry = widgets::button("Retry", &[], self.on(App::refresh_task_tree));
        retry.set_halign(gtk::Align::Center);
        holder.append(&retry);
        page.body.append(&holder);
    }

    fn agents_group(&self, page: &AgentsPage, group: &TaskTreeGroup) {
        let open = page
            .expanded
            .borrow()
            .get(&group.id)
            .copied()
            .unwrap_or(!group.collapsed_by_default);
        let heading = self.agents_row(&group.heading, Some(open));
        let weak = self.downgrade();
        let id = group.id.clone();
        let toggle = gtk::GestureClick::new();
        toggle.connect_released(move |gesture, _, _, _| {
            // The chevron toggles; the rest of the heading opens its agent.
            let Some(app) = weak.upgrade() else {
                return;
            };
            let _ = gesture;
            if let Some(shell) = app.shell() {
                let mut expanded = shell.pages.agents.expanded.borrow_mut();
                let now = expanded.get(&id).copied().unwrap_or(open);
                expanded.insert(id.clone(), !now);
            }
            app.render_agents();
        });
        if let Some(chevron) = heading.last_child() {
            // A task with nothing under it has nothing to fold.
            if group.rows.is_empty() {
                heading.remove(&chevron);
            } else {
                chevron.add_controller(toggle);
            }
        }
        page.body.append(&heading);
        if !open {
            return;
        }
        let rows = vbox(0, &["task-tree-children"]);
        for row in &group.rows {
            rows.append(&self.agents_row(row, None));
        }
        page.body.append(&rows);
    }

    /// One row; headings get their chevron (`open`) last.
    fn agents_row(&self, row: &TaskTreeRow, open: Option<bool>) -> gtk::Box {
        let line = hbox(10, &["task-tree-row"]);
        widgets::pad(&line, 0, Some(8), None);
        super::zoom::size(&line, -1, if row.depth == 0 { 44 } else { 36 });
        append_guides(&line, row.depth);
        if let Some(picture) = row_avatar(row) {
            line.append(&picture);
        }
        line.append(&row_words(row));
        if let Some(trailing) = &row.trailing {
            line.append(&text(trailing, &["secondary"]));
        }
        if let Some(accessory) = &row.accessory {
            line.append(&self.agents_accessory(accessory));
        }
        if let Some(open) = open {
            line.append(&chevron(open));
        }
        if row.agent_endpoint.is_some() || row.session_id.is_some() {
            self.open_on_click(&line, row, open.is_some());
        }
        line
    }

    /// A click opens the row's session or messages its agent; on a heading,
    /// a click on the chevron only toggles it.
    fn open_on_click(&self, line: &gtk::Box, row: &TaskTreeRow, heading: bool) {
        widgets::action_cursor(line);
        let click = gtk::GestureClick::new();
        let weak = self.downgrade();
        let target = row.clone();
        click.connect_released(move |gesture, _, x, _| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let on_chevron = gesture
                .widget()
                .is_some_and(|widget| x >= f64::from(widget.width() - 32));
            if heading && on_chevron {
                return;
            }
            app.open_task_tree_row(&target);
        });
        line.add_controller(click);
    }

    fn agents_accessory(&self, accessory: &TaskTreeAccessory) -> gtk::Widget {
        let label = accessory.label();
        let widget: gtk::Widget = match accessory {
            TaskTreeAccessory::PullRequest { url, tint } => {
                let class = match tint {
                    PrTint::Passing => "pr-passing",
                    PrTint::Failing => "pr-failing",
                    PrTint::Merged => "pr-merged",
                    PrTint::Neutral => "pr-neutral",
                };
                let url = url.clone();
                let open = self.on(move |app| app.open_url(&url));
                let button = widgets::button("PR", &["flat", "task-tree-pr", class], open);
                button.upcast()
            }
            TaskTreeAccessory::Settled => {
                let image = widgets::icon("object-select-symbolic", 14);
                image.add_css_class("tertiary");
                image.upcast()
            }
            TaskTreeAccessory::Working => square("task-square-green").upcast(),
            TaskTreeAccessory::Attention(elapsed) => {
                let holder = hbox(6, &[]);
                if let Some(elapsed) = elapsed {
                    holder.append(&text(elapsed, &["warn"]));
                }
                holder.append(&square("task-square-orange"));
                holder.upcast()
            }
            TaskTreeAccessory::Waiting(elapsed) => {
                text(elapsed.as_deref().unwrap_or_default(), &["tertiary"]).upcast()
            }
        };
        widget.set_tooltip_text(Some(&label));
        widgets::name(&widget, &label);
        widget.set_valign(gtk::Align::Center);
        widget
    }

    /// A task with a session on this computer opens it; otherwise its agent
    /// gets a message.
    fn open_task_tree_row(&self, row: &TaskTreeRow) {
        if let Some(session) = row
            .session_id
            .as_deref()
            .and_then(|id| self.task_tree_session(id))
        {
            self.open_session_conversation(&session);
        } else if let Some(endpoint) = &row.agent_endpoint {
            self.show_message_composer(endpoint);
        }
    }

    fn task_tree_session(&self, id: &str) -> Option<LocalSessionRow> {
        self.with_state(|state| {
            merge_local_sessions(&state.sessions, &state.local_sessions)
                .into_iter()
                .find(|row| {
                    row.upload
                        .as_ref()
                        .is_some_and(|upload| upload.session_id == id)
                        || row
                            .relay
                            .as_ref()
                            .is_some_and(|relay| relay.target.id == id)
                })
        })
    }
}

fn square(class: &str) -> gtk::Box {
    let square = hbox(0, &["task-square", class]);
    super::zoom::size(&square, 8, 8);
    square.set_valign(gtk::Align::Center);
    square
}

fn placeholder(title: &str, detail: Option<&str>) -> gtk::Box {
    let holder = vbox(8, &[]);
    holder.set_valign(gtk::Align::Center);
    widgets::pad(&holder, 48, None, Some(48));
    holder.append(&text(title, &["placeholder-title"]).centered().wrapped());
    if let Some(detail) = detail {
        holder.append(&text(detail, &["secondary"]).centered().wrapped());
    }
    holder
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The tree's guide: a vertical line per level with a tick to the row.
fn append_guides(line: &gtk::Box, depth: usize) {
    for level in 0..depth {
        let guide = hbox(0, &["task-tree-guide"]);
        if level + 1 == depth {
            guide.add_css_class("task-tree-tick");
        }
        super::zoom::size(&guide, 18, -1);
        line.append(&guide);
    }
}

/// An orchestrator's picture with its online dot, or an agent's; none for
/// sections and tasks.
fn row_avatar(row: &TaskTreeRow) -> Option<gtk::Widget> {
    match &row.kind {
        TaskTreeRowKind::Manager { online } => {
            let color = if *online == Some(true) {
                Color::Green
            } else {
                Color::Grey
            };
            let dot = Dot::colored(8, color);
            Some(widgets::with_dot(&avatar(&row.title, None, 28), &dot).upcast())
        }
        TaskTreeRowKind::Agent => Some(avatar(&row.title, None, 20).upcast()),
        TaskTreeRowKind::Section | TaskTreeRowKind::Task => None,
    }
}

/// The row's title over its detail.
fn row_words(row: &TaskTreeRow) -> gtk::Box {
    let words = vbox(1, &[]);
    words.set_hexpand(true);
    words.set_valign(gtk::Align::Center);
    let title_classes: &[&str] = match (row.depth == 0, row.dimmed) {
        (true, _) => &["task-tree-heading"],
        (false, true) => &["tertiary"],
        (false, false) => &[],
    };
    words.append(&text(&row.title, title_classes).ellipsized());
    if let Some(detail) = &row.detail {
        words.append(&text(detail, &["secondary", "page-subtitle"]).ellipsized());
    }
    words
}

/// A heading's fold control.
fn chevron(open: bool) -> gtk::Image {
    let (name, tip) = if open {
        ("pan-down-symbolic", "Collapse")
    } else {
        ("pan-end-symbolic", "Expand")
    };
    let chevron = widgets::icon(name, 14);
    chevron.set_tooltip_text(Some(tip));
    widgets::action_cursor(&chevron);
    chevron
}
