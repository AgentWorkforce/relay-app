//! Your machines' page for another computer: its agents on the relay. An
//! agent opens to its session, read from Agent Relay's history
//! (desktop-core's `chat.history`), newest page first and older pages on
//! request; Message writes to it. The Mac's `MachinePage` and
//! `RemoteSessionView` (`WorkspaceNavigation.swift`) are the reference.
//!
//! The core serves `chat.history` only on a build with Skip; on one
//! without (a site build, `skip::available`) an agent does not open, and
//! Message is all its row offers.

use super::app::App;
use super::state::{Page, RemoteSession};
use super::widgets::{self, clear, hbox, text, vbox, Dot, LabelStyle};
use crate::models::{
    elsewhere_activity, machine_agent_detail, machine_agents_text, ChatActivity, WorkspaceMachine,
    MACHINE_EMPTY, MACHINE_MESSAGE, MACHINE_OPEN_SESSION, REMOTE_AGENT, REMOTE_BACK,
    REMOTE_EARLIER, REMOTE_EMPTY, REMOTE_LOADING, REMOTE_NO_SESSION, REMOTE_READING, REMOTE_YOU,
};
use agent_relay_desktop_core::contract::chat::{ChatHistoryParams, SessionEvent};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::skip;
use agent_relay_node::relay::people::RosterAgent;
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;

/// The page's widgets.
pub struct MachinePage {
    pub root: gtk::Box,
    /// What the page was last drawn from.
    drawn: RefCell<String>,
}

impl MachinePage {
    pub fn build() -> MachinePage {
        let root = vbox(0, &["machine-page"]);
        root.set_hexpand(true);
        root.set_vexpand(true);
        MachinePage {
            root,
            drawn: RefCell::default(),
        }
    }
}

impl App {
    /// Shows a Your machines row: this computer's sessions, or another
    /// computer's agents.
    pub(in crate::ui) fn show_machine(&self, machine: &WorkspaceMachine) {
        if machine.id == WorkspaceMachine::THIS_COMPUTER {
            self.go(Page::Sessions);
            self.set_session_search("");
            return;
        }
        let identity = self.projects_identity();
        self.update_state(|state| {
            let other = state.workspace.remote.as_ref().is_some_and(|remote| remote.identity != identity);
            if other || state.workspace.machine.as_deref() != Some(machine.id.as_str()) {
                state.workspace.remote = None;
            }
            state.workspace.machine = Some(machine.id.clone());
        });
        if self.page() == Page::Machine {
            self.render_chrome();
            self.render_page();
        } else {
            self.go(Page::Machine);
        }
    }

    /// Opens an agent's session on the machine page.
    fn open_remote_session(&self, agent: &RosterAgent) {
        if !skip::available() {
            return;
        }
        let identity = self.projects_identity();
        self.update_state(|state| state.workspace.remote = Some(RemoteSession::new(agent.clone(), identity)));
        self.render_machine_page();
        self.read_remote_session();
    }

    /// Reads the open session's next page: the newest first, then older.
    fn read_remote_session(&self) {
        if !skip::available() {
            return;
        }
        let params = self.update_state(|state| {
            let remote = state.workspace.remote.as_mut()?;
            let id = remote.agent.session_id.clone().filter(|id| !id.is_empty())?;
            if remote.loading {
                return None;
            }
            remote.loading = true;
            Some(ChatHistoryParams {
                session_id: id,
                source: remote.agent.provider.clone(),
                cursor: remote.cursor.clone(),
            })
        });
        let Some(params) = params else {
            self.update_state(|state| {
                if let Some(remote) = state.workspace.remote.as_mut() {
                    remote.loaded = true;
                }
            });
            self.render_machine_page();
            return;
        };
        let session = params.session_id.clone();
        let identity = self.projects_identity();
        self.render_machine_page();
        self.call::<method::ChatHistory>(params, move |app, result| {
            // An answer read for another person or workspace lands nowhere.
            let current = app.projects_identity() == identity;
            app.update_state(|state| {
                // Nor does one for a session no longer open.
                let Some(remote) = state.workspace.remote.as_mut().filter(|remote| {
                    current && remote.identity == identity && remote.agent.session_id.as_deref() == Some(session.as_str())
                })
                else {
                    return;
                };
                remote.loading = false;
                remote.loaded = true;
                match result {
                    Ok(page) => {
                        // Pages come newest first; the page reads oldest to newest.
                        let mut events = page.events;
                        events.sort_by(|left, right| left.ts.cmp(&right.ts));
                        events.append(&mut remote.events);
                        remote.events = events;
                        remote.cursor = page.next_cursor;
                        remote.error = None;
                    }
                    Err(error) => remote.error = Some(error.message),
                }
            });
            app.render_machine_page();
        });
    }

    /// Draws the machine's agents, or the session opened from them.
    pub(in crate::ui) fn render_machine_page(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.machine;
        let machines = self.workspace_machines();
        let identity = self.projects_identity();
        let (id, remote, roster) = self.with_state(|state| {
            // A session opened for another person or workspace never shows.
            let remote = state
                .workspace
                .remote
                .clone()
                .filter(|remote| skip::available() && remote.identity == identity);
            (state.workspace.machine.clone(), remote, state.roster.clone())
        });
        let machine = id.as_ref().and_then(|id| machines.iter().find(|machine| &machine.id == id));
        let groups: Vec<(Option<String>, Vec<RosterAgent>)> = machine
            .map(|machine| {
                machine
                    .agent_groups(&roster)
                    .into_iter()
                    .map(|(title, agents)| (title, agents.into_iter().cloned().collect()))
                    .collect()
            })
            .unwrap_or_default();
        let agents: Vec<&RosterAgent> = groups.iter().flat_map(|(_, agents)| agents).collect();
        let signature = format!("{machine:?}|{groups:?}|{remote:?}");
        if *page.drawn.borrow() == signature {
            return;
        }
        *page.drawn.borrow_mut() = signature;
        clear(&page.root);
        if let Some(remote) = remote {
            self.render_remote_session(&page.root, &remote);
            return;
        }
        let header = hbox(10, &[]);
        super::zoom::size(&header, -1, 52);
        widgets::pad(&header, 0, Some(24), None);
        let name = machine.map(|machine| machine.name.clone()).or(id).unwrap_or_default();
        let title = text(&name, &["row-title", "machine-title"]).ellipsized();
        title.set_valign(gtk::Align::Center);
        header.append(&title);
        let count = text(&machine_agents_text(agents.len()), &["caption", "secondary"]);
        count.set_valign(gtk::Align::Center);
        header.append(&count);
        page.root.append(&header);
        page.root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        if agents.is_empty() {
            let empty = text(MACHINE_EMPTY, &["secondary"]).wrapped();
            widgets::pad(&empty, 24, None, None);
            page.root.append(&empty);
            return;
        }
        let list = vbox(0, &[]);
        for (title, agents) in &groups {
            // Cloud servers lists its agents server by server.
            if let Some(title) = title {
                let heading = text(title, &["caption", "secondary", "row-title"]);
                heading.set_xalign(0.0);
                crate::ui::zoom::margins(&heading, 14, 24, 6, 24);
                list.append(&heading);
            }
            for agent in agents {
                list.append(&self.machine_agent_row(agent));
                list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
        }
        page.root.append(&widgets::scrolled(&list));
    }

    fn machine_agent_row(&self, agent: &RosterAgent) -> gtk::Box {
        let row = hbox(12, &[]);
        widgets::pad(&row, 4, Some(16), None);
        let content = hbox(12, &[]);
        widgets::pad(&content, 6, Some(8), None);
        content.append(&widgets::agent_badge(agent.provider.as_deref().unwrap_or_default(), 24));
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        words.append(&text(&agent.name, &["row-title"]).ellipsized());
        words.append(&text(&machine_agent_detail(agent), &["caption", "secondary"]).ellipsized());
        content.append(&words);
        content.append(&activity(elsewhere_activity(agent)));
        if skip::available() {
            let open = gtk::Button::new();
            open.add_css_class("sidebar-row");
            open.set_hexpand(true);
            widgets::action_cursor(&open);
            open.set_tooltip_text(Some(MACHINE_OPEN_SESSION));
            open.set_child(Some(&content));
            widgets::name(&open, &format!("{}: {MACHINE_OPEN_SESSION}", agent.name));
            let shown = agent.clone();
            let show = self.on(move |app| app.open_remote_session(&shown));
            open.connect_clicked(move |_| show());
            row.append(&open);
        } else {
            // Nothing to open: the row is the agent, and Message.
            content.set_hexpand(true);
            row.append(&content);
        }
        row.append(&self.message_button(agent));
        row
    }

    fn message_button(&self, agent: &RosterAgent) -> gtk::Button {
        let endpoint = agent.address.clone().unwrap_or_else(|| agent.name.clone());
        let button = widgets::button(MACHINE_MESSAGE, &["flat"], {
            let message = self.on(move |app| app.show_message_composer(&endpoint));
            move || message()
        });
        button.set_valign(gtk::Align::Center);
        button
    }

    fn render_remote_session(&self, root: &gtk::Box, remote: &RemoteSession) {
        let agent = &remote.agent;
        let header = hbox(12, &[]);
        super::zoom::size(&header, -1, 56);
        widgets::pad(&header, 0, Some(20), None);
        let back = widgets::labeled_button(REMOTE_BACK, "go-previous-symbolic", &["flat"], {
            let back = self.on(|app| {
                app.update_state(|state| state.workspace.remote = None);
                app.render_machine_page();
            });
            move || back()
        });
        back.set_valign(gtk::Align::Center);
        header.append(&back);
        let badge = widgets::agent_badge(agent.provider.as_deref().unwrap_or_default(), 24);
        badge.set_valign(gtk::Align::Center);
        header.append(&badge);
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&text(&agent.name, &["row-title"]).ellipsized());
        words.append(&text(&machine_agent_detail(agent), &["caption", "secondary"]).ellipsized());
        header.append(&words);
        header.append(&self.message_button(agent));
        root.append(&header);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let note = |words: &str| {
            let label = text(words, &["secondary"]).wrapped();
            widgets::pad(&label, 24, None, None);
            label
        };
        if agent.session_id.as_deref().is_none_or(str::is_empty) {
            root.append(&note(REMOTE_NO_SESSION));
        } else if !remote.loaded {
            let loading = super::home::reading(REMOTE_LOADING);
            widgets::pad(&loading, 24, None, None);
            root.append(&loading);
        } else if let (Some(error), true) = (&remote.error, remote.events.is_empty()) {
            root.append(&note(error));
        } else if remote.events.is_empty() {
            root.append(&note(REMOTE_EMPTY));
        } else {
            self.render_remote_events(root, remote);
        }
    }

    /// The session's events, oldest to newest, with Show earlier above
    /// them while there are older pages.
    fn render_remote_events(&self, root: &gtk::Box, remote: &RemoteSession) {
        let column = vbox(14, &[]);
        widgets::pad(&column, 24, None, None);
        super::zoom::size(&column, 820, -1);
        column.set_halign(gtk::Align::Center);
        if remote.cursor.is_some() {
            let earlier = widgets::button(
                if remote.loading { REMOTE_READING } else { REMOTE_EARLIER },
                &["flat"],
                {
                    let earlier = self.on(App::read_remote_session);
                    move || earlier()
                },
            );
            earlier.set_sensitive(!remote.loading);
            earlier.set_halign(gtk::Align::Start);
            column.append(&earlier);
        }
        for event in &remote.events {
            if let Some(row) = event_row(event) {
                column.append(&row);
            }
        }
        let scroll = widgets::scrolled(&column);
        root.append(&scroll);
        // The newest is at the bottom, as the Mac's scroll anchor.
        if remote.events.len() > 0 && !remote.loading {
            let scroll = scroll.downgrade();
            gtk::glib::idle_add_local_once(move || {
                if let Some(scroll) = scroll.upgrade() {
                    let adjustment = scroll.vadjustment();
                    adjustment.set_value(adjustment.upper());
                }
            });
        }
    }
}

/// What an agent is doing, with a dot: green while working.
fn activity(activity: ChatActivity) -> gtk::Box {
    let row = hbox(5, &[]);
    super::zoom::size(&row, 90, -1);
    row.set_valign(gtk::Align::Center);
    let color = if activity == ChatActivity::Working {
        widgets::Color::Green
    } else {
        widgets::Color::Grey
    };
    row.append(&Dot::colored(6, color).widget);
    row.append(&text(activity.label(), &["caption", "secondary"]));
    row
}

/// A tool call as one line, or a message with who wrote it.
fn event_row(event: &SessionEvent) -> Option<gtk::Box> {
    let content = event.content.as_deref().unwrap_or_default().trim();
    if let Some(tool) = &event.tool_name {
        let row = hbox(6, &[]);
        row.append(&widgets::icon("applications-engineering-symbolic", 11));
        let status = event.tool_status.as_ref().map(|status| format!(" · {status}")).unwrap_or_default();
        row.append(&text(&format!("{tool}{status}"), &["caption", "secondary"]));
        return Some(row);
    }
    if content.is_empty() {
        return None;
    }
    let row = vbox(4, &[]);
    let who = event.actor_name.clone().unwrap_or_else(|| {
        if event.actor_role.as_deref() == Some("user") { REMOTE_YOU } else { REMOTE_AGENT }.to_string()
    });
    row.append(&text(&who, &["caption", "secondary"]));
    row.append(&super::transcript::markdown_box(content));
    Some(row)
}
