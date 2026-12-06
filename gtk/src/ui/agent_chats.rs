//! Sessions' list of agent chats beside "Pick a chat to read it.": Chats,
//! filtered to all, needing the person or active, or Topics: the pipeline's
//! work groups when they could be read (`work_group_topics.rs`), else
//! Skip's projects, labeled as Skip's. A chat opens in Chat. The header's
//! search and a saved view narrow the chats, and scrolling near the end
//! reads older history. The Mac's `AgentChatsPanel.swift` is the reference,
//! word for word.

use super::app::App;
use super::home::{reading, topic_row};
use super::widgets::{self, clear, hbox, text, vbox, Dot, LabelStyle};
use crate::models::{
    chat_key, session_is_active, topic_age, LocalSessionRow, TopicsSource, AGENT_CHATS_ACTIVE, AGENT_CHATS_ALL,
    AGENT_CHATS_CHATS, AGENT_CHATS_NEEDS_YOU, AGENT_CHATS_PICK, AGENT_CHATS_SEARCH_TOPICS,
    AGENT_CHATS_TOPICS, HOME_READING, TOPICS_EMPTY, TOPICS_GROUP, TOPICS_GROUPING,
    TOPICS_NO_MATCH,
};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

/// Where the list's mode is kept between launches, as the Mac's
/// `agentChats.mode`.
const MODE_KEY: &str = "agentChats.mode";
/// The most chats drawn at once.
const SHOWN: usize = 300;
const WIDTH: i32 = 380;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    All,
    NeedsYou,
    Active,
}

/// The list's widgets.
pub struct AgentChatsPanel {
    /// The list beside its placeholder: the Sessions page's content.
    pub root: gtk::Box,
    chats_mode: gtk::ToggleButton,
    topics_mode: gtk::ToggleButton,
    search: gtk::SearchEntry,
    chips: gtk::Box,
    /// Where the topics come from, under the picker while Topics shows.
    topics_source: gtk::Label,
    list: gtk::Box,
    /// The list's scrolling, which reads older history near its end.
    pub scroller: gtk::ScrolledWindow,
    filter: Cell<Filter>,
    /// What the list was last drawn from.
    drawn: RefCell<String>,
    /// The `SOURCE:ID` of each chat drawn, in order.
    keys: RefCell<Vec<String>>,
}

impl AgentChatsPanel {
    /// The list beside its placeholder.
    pub fn build() -> AgentChatsPanel {
        let root = hbox(0, &[]);
        let side = vbox(10, &["sidebar", "agent-chats"]);
        widgets::pad(&side, 12, None, None);
        super::zoom::size(&side, WIDTH, -1);
        side.set_hexpand(false);
        let modes = hbox(0, &["linked"]);
        modes.set_homogeneous(true);
        let chats_mode = gtk::ToggleButton::with_label(AGENT_CHATS_CHATS);
        let topics_mode = gtk::ToggleButton::with_label(AGENT_CHATS_TOPICS);
        topics_mode.set_group(Some(&chats_mode));
        modes.append(&chats_mode);
        modes.append(&topics_mode);
        side.append(&modes);
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some(AGENT_CHATS_SEARCH_TOPICS));
        widgets::name(&search, AGENT_CHATS_SEARCH_TOPICS);
        side.append(&search);
        let chips = hbox(4, &[]);
        side.append(&chips);
        let topics_source = super::work_group_topics::source_label();
        side.append(&topics_source);
        let list = vbox(0, &[]);
        let scroller = widgets::scrolled(&list);
        side.append(&scroller);
        // The Mac's 380 points when there is room; a narrow or zoomed
        // window scrolls the list sideways rather than overflowing.
        let narrow = gtk::ScrolledWindow::new();
        narrow.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
        narrow.set_vexpand(true);
        narrow.set_propagate_natural_width(true);
        narrow.set_hexpand(false);
        narrow.set_child(Some(&side));
        root.append(&narrow);
        root.append(&gtk::Separator::new(gtk::Orientation::Vertical));

        let placeholder = vbox(8, &[]);
        placeholder.set_hexpand(true);
        placeholder.set_valign(gtk::Align::Center);
        placeholder.set_halign(gtk::Align::Center);
        let glyph = widgets::icon("user-available-symbolic", 28);
        glyph.add_css_class("secondary");
        placeholder.append(&glyph);
        placeholder.append(&text(AGENT_CHATS_PICK, &["secondary"]).centered().wrapped());
        root.append(&placeholder);
        AgentChatsPanel {
            root,
            chats_mode,
            topics_mode,
            search,
            chips,
            topics_source,
            list,
            scroller,
            filter: Cell::new(Filter::All),
            drawn: RefCell::default(),
            keys: RefCell::default(),
        }
    }

    /// The chats drawn, by `SOURCE:ID`; none while Topics shows.
    pub fn row_keys(&self) -> Vec<String> {
        self.keys.borrow().clone()
    }

    /// Whether reaching the list's end reads older history: under All
    /// chats only, as on the Mac; needing you and active chats are recent.
    pub fn reads_older_history(&self) -> bool {
        !self.topics_mode.is_active() && self.filter.get() == Filter::All
    }
}

impl App {
    /// Connects the list's own controls; built once with the shell.
    pub(super) fn connect_agent_chats(&self, panel: &AgentChatsPanel) {
        let topics = self.agent_chats_topics();
        panel.chats_mode.set_active(!topics);
        panel.topics_mode.set_active(topics);
        let weak = self.downgrade();
        panel.topics_mode.connect_toggled(move |toggle| {
            if let Some(app) = weak.upgrade() {
                let value = if toggle.is_active() { "Topics" } else { "Chats" };
                if let Err(error) = app
                    .inner
                    .prefs
                    .borrow_mut()
                    .set(MODE_KEY, serde_json::Value::String(value.into()))
                {
                    eprintln!("Agent Relay could not save the agent chats' mode: {error}");
                }
                app.render_agent_chats();
                app.refresh_work_groups();
            }
        });
        let render = self.on(App::render_agent_chats);
        panel.search.connect_search_changed(move |_| render());
        self.connect_session_pagination(&panel.scroller.vadjustment());
        self.watch_work_groups(&panel.root);
    }

    /// Whether the list shows Topics.
    pub(in crate::ui) fn agent_chats_topics(&self) -> bool {
        self.prefs().get(MODE_KEY).and_then(|value| value.as_str()) == Some("Topics")
    }

    /// Draws the chats or the topics from what was last read.
    pub(in crate::ui) fn render_agent_chats(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let panel = &shell.agent_chats;
        let topics = self.agent_chats_topics();
        panel.search.set_visible(topics);
        panel.chips.set_visible(!topics);
        panel.topics_source.set_visible(topics);
        if topics {
            self.render_agent_topics(panel);
        } else {
            self.render_agent_chat_rows(panel);
        }
    }

    fn render_agent_chat_rows(&self, panel: &AgentChatsPanel) {
        let rows = self.session_rows();
        let needs: HashSet<String> = self.with_state(|state| state.workspace.needs_you());
        let now = chrono::Utc::now();
        let now_ms = now.timestamp_millis();
        let active = |row: &LocalSessionRow| {
            row.relay
                .as_ref()
                .is_some_and(|session| session_is_active(session, now_ms))
        };
        let needing = rows.iter().filter(|row| needs.contains(&row.session_id())).count();
        let running = rows.iter().filter(|row| active(row)).count();
        let filter = panel.filter.get();
        let selected = self
            .with_chat(|page| page.selected.borrow().clone())
            .flatten();
        let shown: Vec<&LocalSessionRow> = rows
            .iter()
            .filter(|row| match filter {
                Filter::All => true,
                Filter::NeedsYou => needs.contains(&row.session_id()),
                Filter::Active => active(row),
            })
            .take(SHOWN)
            .collect();
        let ages: Vec<String> = shown
            .iter()
            .map(|row| topic_age(row.updated().and_then(chrono::DateTime::from_timestamp_millis), now))
            .collect();
        let signature = format!(
            "chats|{filter:?}|{}|{needing}|{running}|{selected:?}|{ages:?}|{:?}",
            rows.len(),
            shown.iter().map(|row| (row.key(), row.title(), active(row), needs.contains(&row.session_id()))).collect::<Vec<_>>()
        );
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.chips);
        for (value, label, count) in [
            (Filter::All, AGENT_CHATS_ALL, rows.len()),
            (Filter::NeedsYou, AGENT_CHATS_NEEDS_YOU, needing),
            (Filter::Active, AGENT_CHATS_ACTIVE, running),
        ] {
            panel.chips.append(&self.chip(value, label, count, filter == value));
        }
        clear(&panel.list);
        *panel.keys.borrow_mut() = shown.iter().map(|row| row.key()).collect();
        for (row, age) in shown.iter().zip(&ages) {
            let key = chat_key(row);
            panel.list.append(&self.agent_chat_row(
                row,
                age,
                needs.contains(&row.session_id()),
                active(row),
                selected.as_deref() == Some(key.as_str()),
            ));
            panel.list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }

    fn chip(&self, value: Filter, label: &str, count: usize, selected: bool) -> gtk::Button {
        let content = hbox(4, &[]);
        content.append(&text(label, &["caption", if selected { "row-title" } else { "secondary" }]));
        content.append(&text(&widgets::grouped(count), &["caption", "secondary", "count"]));
        let button = gtk::Button::new();
        button.set_child(Some(&content));
        button.add_css_class("sidebar-row");
        if selected {
            button.add_css_class("selected");
        }
        widgets::action_cursor(&button);
        widgets::name(&button, &format!("{label} {count}"));
        let choose = self.on(move |app| {
            if let Some(shell) = app.shell() {
                shell.agent_chats.filter.set(value);
            }
            app.render_agent_chats();
        });
        button.connect_clicked(move |_| choose());
        button
    }

    fn agent_chat_row(&self, row: &LocalSessionRow, age: &str, needs: bool, active: bool, selected: bool) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("sidebar-row");
        if selected {
            button.add_css_class("selected");
        }
        widgets::action_cursor(&button);
        let content = hbox(10, &[]);
        widgets::pad(&content, 10, Some(6), None);
        let color = if needs {
            widgets::Color::Orange
        } else if active {
            widgets::Color::Green
        } else {
            widgets::Color::Grey
        };
        let badge = widgets::with_dot(&widgets::agent_badge(&row.icon_source(), 28), &Dot::colored(8, color));
        badge.set_valign(gtk::Align::Start);
        content.append(&badge);
        let words = vbox(3, &[]);
        words.set_hexpand(true);
        let top = hbox(6, &[]);
        let title = text(&row.title(), &["row-title"]).ellipsized();
        title.set_hexpand(true);
        top.append(&title);
        top.append(&text(age, &["caption", "secondary"]));
        words.append(&top);
        let line = hbox(6, &[]);
        if needs {
            let warning = hbox(4, &["warn"]);
            warning.append(&widgets::icon("dialog-warning-symbolic", 11));
            warning.append(&text(AGENT_CHATS_NEEDS_YOU, &["caption", "warn"]));
            line.append(&warning);
        }
        let registration = row.relay.as_ref().and_then(|session| session.registration.as_ref());
        let agent = registration.map(|registration| registration.alias.clone().unwrap_or_else(|| registration.name.clone()));
        let project = row.project();
        let subtitle: Vec<String> = agent.into_iter().chain((!project.is_empty()).then_some(project)).collect();
        line.append(&text(&subtitle.join(" · "), &["caption", "secondary"]).ellipsized());
        words.append(&line);
        content.append(&words);
        button.set_child(Some(&content));
        widgets::name(&button, &row.title());
        button.set_widget_name(&format!("agent-chat {}", row.key()));
        let row = row.clone();
        let open = self.on(move |app| app.open_session_conversation(&row));
        button.connect_clicked(move |_| open());
        button
    }

    fn render_agent_topics(&self, panel: &AgentChatsPanel) {
        let source = self.topics_source();
        panel.topics_source.set_label(source.label());
        if let TopicsSource::WorkGroups(groups) = &source {
            panel.keys.borrow_mut().clear();
            self.render_work_group_topics(groups, &panel.search.text(), &panel.list, &panel.drawn);
            return;
        }
        let search = panel.search.text().trim().to_lowercase();
        let (topics, projects, error, loading, open, missing) = self.with_state(|state| {
            let workspace = &state.workspace;
            (
                workspace.topics(),
                workspace.projects.clone(),
                workspace.projects_error.clone(),
                workspace.projects_loading,
                workspace.open_topics.clone(),
                workspace.missing.clone(),
            )
        });
        let topics: Vec<_> = topics
            .into_iter()
            .filter(|topic| {
                search.is_empty()
                    || topic.name.to_lowercase().contains(&search)
                    || topic.summary.to_lowercase().contains(&search)
            })
            .collect();
        let now = chrono::Utc::now();
        let ages: Vec<String> = topics.iter().map(|topic| topic_age(topic.updated_at, now)).collect();
        let signature = format!("topics|{search}|{topics:?}|{projects:?}|{error:?}|{loading}|{open:?}|{missing:?}|{ages:?}");
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.list);
        panel.keys.borrow_mut().clear();
        if topics.is_empty() {
            let empty = vbox(8, &[]);
            super::zoom::margins(&empty, 8, 0, 8, 0);
            let building = loading || projects.as_ref().is_some_and(|projects| projects.refreshing);
            if !search.is_empty() {
                empty.append(&text(TOPICS_NO_MATCH, &["caption", "secondary"]));
            } else if building && projects.is_some() {
                empty.append(&reading(TOPICS_GROUPING));
            } else if let Some(error) = &error {
                empty.append(&text(error, &["caption", "warn"]).wrapped());
            } else if projects.is_none() {
                empty.append(&reading(HOME_READING));
            } else {
                empty.append(&text(TOPICS_EMPTY, &["caption", "secondary"]).wrapped());
            }
            if search.is_empty() && !building {
                let group = widgets::button(TOPICS_GROUP, &["flat"], {
                    let group = self.on(|app| app.refresh_projects(true));
                    move || group()
                });
                group.set_halign(gtk::Align::Start);
                empty.append(&group);
            }
            panel.list.append(&empty);
            return;
        }
        for (topic, age) in topics.iter().zip(&ages) {
            panel.list.append(&topic_row(self, topic, age, open.contains(&topic.id), &missing));
            panel.list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }
}
