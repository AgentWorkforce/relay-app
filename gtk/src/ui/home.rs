//! Home, the window's first page: the person's conversation with Skip,
//! their direct messages with it on Agent Relay (`skip_panel.rs`), and the
//! current work under it, Skip's projects, in place of a needs-you list. The Mac's
//! `HomePage.swift` is the reference, word for word.
//!
//! The projects are desktop-core's `chat.projects`; `chat.projects.refresh`
//! asks Cloud to group the sessions again. Topics on Sessions
//! (`agent_chats.rs`) lists the same projects with [`topic_row`] when the
//! pipeline's work groups (`work_group_topics.rs`) could not be read.
//!
//! Your work, under the current work, is `personal_work.rs`'s.

use super::app::App;
use super::state::Page;
use super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use crate::models::{
    topic_age, WorkTopic, WorkspaceMachine, HOME_CURRENT_WORK, HOME_EMPTY,
    HOME_NOT_ON_THIS_COMPUTER, HOME_READING, HOME_REFRESH, HOME_TRY_AGAIN,
};
use agent_relay_desktop_core::cloud_chat::SkipWorkState;
use agent_relay_desktop_core::contract::chat::ProjectSession;
use agent_relay_desktop_core::contract::method;
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::RefCell;
use std::time::Duration;

/// How often Home reads the projects again while it is shown.
const PROJECTS_EVERY: Duration = Duration::from_secs(180);
/// How often a shown session's presence in Your work is checked again, so
/// it lapses at its expiry without another read; the Mac's 30 seconds.
const PRESENCE_EVERY: Duration = Duration::from_secs(30);
/// While Cloud builds the projects, they are read this often…
const BUILDING_EVERY: Duration = Duration::from_secs(5);
/// …this many times at most: two minutes.
const BUILDING_READS: u32 = 24;
/// The reading column's width, as the Mac's.
const COLUMN_WIDTH: i32 = 640;

/// Home's widgets.
pub struct HomePage {
    pub root: gtk::ScrolledWindow,
    current_work: gtk::Box,
    /// What the current work was last drawn from.
    drawn: RefCell<String>,
    pub(in crate::ui) personal_work: gtk::Box,
    /// What Your work was last drawn from.
    pub(in crate::ui) personal_drawn: RefCell<String>,
}

impl HomePage {
    /// Home around Skip's conversation (`conversation`).
    pub fn build(app: &App, conversation: &impl IsA<gtk::Widget>) -> HomePage {
        let column = vbox(28, &[]);
        widgets::pad(&column, 36, Some(28), None);
        super::zoom::size(&column, COLUMN_WIDTH, -1);
        column.set_halign(gtk::Align::Center);
        column.set_valign(gtk::Align::Center);
        column.set_vexpand(true);
        column.append(conversation);
        let current_work = vbox(10, &[]);

        let personal_work = vbox(10, &[]);

        let root = widgets::scrolled(&column);
        root.add_css_class("home-page");
        let (weak, page) = (app.downgrade(), root.downgrade());
        glib::timeout_add_local(PROJECTS_EVERY, move || {
            let (Some(app), Some(_)) = (weak.upgrade(), page.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if app.page() == Page::Home && app.window().is_visible() {
                app.render_skip_panel();
            }
            glib::ControlFlow::Continue
        });
        let (weak, page) = (app.downgrade(), root.downgrade());
        glib::timeout_add_local(PRESENCE_EVERY, move || {
            let (Some(app), Some(_)) = (weak.upgrade(), page.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if app.page() == Page::Home && app.window().is_visible() {
                app.render_home();
            }
            glib::ControlFlow::Continue
        });
        HomePage {
            root,
            current_work,
            drawn: RefCell::default(),
            personal_work,
            personal_drawn: RefCell::default(),
        }
    }
}

impl App {
    // The projects.

    /// Whose projects these are: another person, workspace or site starts
    /// over.
    pub(in crate::ui) fn projects_identity(&self) -> String {
        self.with_state(|state| {
            let account = state.account();
            format!(
                "{}|{}|{}",
                account.site_url.unwrap_or_default(),
                account
                    .person
                    .and_then(|person| person.id.or(person.email))
                    .unwrap_or_default(),
                account.workspace_id.unwrap_or_default()
            )
        })
    }

    /// Reads what Home shows: Skip's projects, and Your work's work groups
    /// when they are attested as the person's.
    pub(in crate::ui) fn refresh_home(&self) {
        self.render_skip_panel();
    }

    /// Reads Skip's projects, or with `refresh` asks Cloud to group the
    /// sessions again. Cloud that has never grouped them is asked once on
    /// its own; while it groups them they are read every few seconds.
    pub fn refresh_projects(&self, refresh: bool) {
        self.read_projects(refresh, 0);
    }

    fn read_projects(&self, refresh: bool, reads: u32) {
        let identity = self.projects_identity();
        self.update_state(|state| {
            let workspace = &mut state.workspace;
            if workspace.projects_identity != identity {
                *workspace = super::state::WorkspaceData {
                    projects_identity: identity.clone(),
                    // The machine row stays chosen; a session opened for
                    // the last person or workspace does not.
                    machine: workspace.machine.take(),
                    ..Default::default()
                };
            }
            workspace.projects_loading = true;
        });
        let done = move |app: &App, result| app.projects_answered(&identity, reads, result);
        self.render_home();
        if refresh {
            self.call::<method::ChatProjectsRefresh>(NoParams {}, done);
        } else {
            self.call::<method::ChatProjects>(NoParams {}, done);
        }
    }

    /// A projects read answered: kept while the same person and workspace
    /// are signed in; a missing report is asked for once, and one being
    /// built is read again shortly.
    fn projects_answered(
        &self,
        identity: &str,
        reads: u32,
        result: Result<
            agent_relay_desktop_core::contract::chat::ProjectsState,
            crate::bridge::CoreError,
        >,
    ) {
        if self.projects_identity() != identity {
            return;
        }
        let (ask, again) = self.update_state(|state| {
            let workspace = &mut state.workspace;
            workspace.projects_loading = false;
            match result {
                Ok(projects) => {
                    let ask = projects.report.is_none()
                        && projects.durable == Some(true)
                        && !projects.refreshing
                        && !workspace.projects_requested;
                    if ask {
                        workspace.projects_requested = true;
                    }
                    let again = projects.refreshing && reads < BUILDING_READS;
                    workspace.projects_error = None;
                    workspace.projects = Some(projects);
                    (ask, again)
                }
                Err(error) => {
                    workspace.projects_error = Some(error.message);
                    (false, false)
                }
            }
        });
        self.projects_changed();
        if ask {
            self.read_projects(true, 0);
        } else if again {
            let weak = self.downgrade();
            glib::timeout_add_local_once(BUILDING_EVERY, move || {
                if let Some(app) = weak.upgrade() {
                    app.read_projects(false, reads + 1);
                }
            });
        }
    }

    /// New projects: Home and Topics.
    fn projects_changed(&self) {
        match self.page() {
            Page::Home => self.render_home(),
            Page::Sessions => self.render_agent_chats(),
            _ => {}
        }
    }

    /// This computer, then every machine with agents on the relay.
    pub(in crate::ui) fn workspace_machines(&self) -> Vec<WorkspaceMachine> {
        let host = glib::host_name().to_string();
        self.with_state(|state| {
            let sessions = state
                .status
                .as_ref()
                .map_or(0, |status| status.total_sessions as usize);
            WorkspaceMachine::list(&host, std::slice::from_ref(&host), sessions, &state.roster)
        })
    }

    /// Opens one of a project's chats, here: false when it is not on this
    /// computer.
    pub(in crate::ui) fn open_project_session(&self, session: &ProjectSession) -> bool {
        let qualified = format!("{}:{}", session.source, session.session_id);
        self.open_skip_session(Some(&qualified))
            || self.open_skip_session(Some(&session.session_id))
    }

    // Drawing.

    /// Draws Home: Skip's conversation and the current work.
    pub fn render_home(&self) {
        self.render_running_now();
        let Some(shell) = self.shell() else {
            return;
        };
        self.render_skip_panel();
        let home = &shell.home;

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
        let now = chrono::Utc::now();
        let ages: Vec<String> = topics
            .iter()
            .map(|topic| topic_age(topic.updated_at, now))
            .collect();
        let signature =
            format!("{topics:?}|{projects:?}|{error:?}|{loading}|{open:?}|{missing:?}|{ages:?}");
        if *home.drawn.borrow() == signature {
            return;
        }
        *home.drawn.borrow_mut() = signature;
        let work = &home.current_work;
        clear(work);
        let header = hbox(8, &[]);
        let title = text(HOME_CURRENT_WORK, &["home-section-title"]);
        title.set_hexpand(true);
        header.append(&title);
        let building = loading
            || projects
                .as_ref()
                .is_some_and(|projects| projects.refreshing);
        if building {
            let spinner = gtk::Spinner::new();
            spinner.start();
            header.append(&spinner);
        }
        let refresh = widgets::button(HOME_REFRESH, &["flat"], {
            let refresh = self.on(|app| app.refresh_projects(true));
            move || refresh()
        });
        refresh.set_sensitive(!loading);
        header.append(&refresh);
        work.append(&header);
        if let Some(headline) = projects
            .as_ref()
            .and_then(|projects| projects.report.as_ref())
            .map(|report| report.briefing.headline.clone())
            .filter(|headline| !headline.is_empty())
        {
            work.append(&text(&headline, &["secondary"]).wrapped());
        }
        if topics.is_empty() {
            if let Some(error) = error {
                let row = hbox(10, &[]);
                row.append(&text(&error, &["caption", "warn"]).wrapped());
                row.append(&widgets::button(HOME_TRY_AGAIN, &["flat"], {
                    let again = self.on(|app| app.refresh_projects(false));
                    move || again()
                }));
                work.append(&row);
            } else if projects.is_none() {
                work.append(&reading(HOME_READING));
            } else {
                work.append(&text(HOME_EMPTY, &["caption", "secondary"]).wrapped());
            }
            return;
        }
        let card = vbox(0, &["home-card"]);
        for (index, topic) in topics.iter().enumerate() {
            if index > 0 {
                card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            card.append(&topic_row(
                self,
                topic,
                &ages[index],
                open.contains(&topic.id),
                &missing,
            ));
        }
        work.append(&card);
    }
}

/// A spinner beside `label`.
pub(in crate::ui) fn reading(label: &str) -> gtk::Box {
    let row = hbox(6, &[]);
    let spinner = gtk::Spinner::new();
    spinner.start();
    row.append(&spinner);
    row.append(&text(label, &["caption", "secondary"]));
    row
}

/// One project, as Current work and Topics list it: name and age, a
/// summary line, its agents, how many chats and how many need the person.
/// Opens to its chats, each of which opens here.
pub(in crate::ui) fn topic_row(
    app: &App,
    topic: &WorkTopic,
    age: &str,
    open: bool,
    missing: &std::collections::HashSet<String>,
) -> gtk::Box {
    let root = vbox(0, &["topic-row"]);
    let header = gtk::Button::new();
    header.add_css_class("flat");
    header.add_css_class("topic-header");
    widgets::action_cursor(&header);
    let content = vbox(6, &[]);
    widgets::pad(&content, 14, None, None);
    let top = hbox(8, &[]);
    let name = text(&topic.name, &["row-title"]).ellipsized();
    name.set_hexpand(true);
    top.append(&name);
    top.append(&text(age, &["caption", "secondary"]));
    content.append(&top);
    if !topic.summary.is_empty() {
        let summary = text(&topic.summary, &["secondary"]).wrapped();
        summary.set_lines(2);
        summary.set_ellipsize(gtk::pango::EllipsizeMode::End);
        content.append(&summary);
    }
    let line = hbox(6, &[]);
    let agents = hbox(2, &[]);
    for source in topic.sources.iter().take(4) {
        agents.append(&widgets::agent_badge(source, 18));
    }
    line.append(&agents);
    let chats = text(&topic.chats_text(), &["caption", "secondary"]);
    chats.set_hexpand(true);
    line.append(&chats);
    if topic.needs_you > 0 {
        let needs = format!("{} need you", topic.needs_you);
        let warning = hbox(4, &[]);
        warning.append(&widgets::icon("dialog-warning-symbolic", 12));
        warning.append(&text(&topic.needs_you.to_string(), &["caption", "warn"]));
        warning.add_css_class("warn");
        warning.set_tooltip_text(Some(&needs));
        widgets::name(&warning, &needs);
        line.append(&warning);
    }
    content.append(&line);
    header.set_child(Some(&content));
    widgets::name(
        &header,
        &format!(
            "{}, {}",
            topic.name,
            if open { "Expanded" } else { "Collapsed" }
        ),
    );
    let id = topic.id.clone();
    let toggle = app.on(move |app| {
        app.update_state(|state| {
            let open = &mut state.workspace.open_topics;
            if !open.remove(&id) {
                open.insert(id.clone());
            }
        });
        app.render_topics();
    });
    header.connect_clicked(move |_| toggle());
    root.append(&header);
    if open {
        let chats = vbox(2, &[]);
        widgets::pad(&chats, 0, Some(14), Some(12));
        if let Some(next) = &topic.next {
            let row = hbox(6, &[]);
            row.append(&widgets::icon("mail-reply-sender-symbolic", 12));
            row.append(&text(next, &["caption", "secondary"]).wrapped());
            super::zoom::margins(&row, 0, 0, 4, 0);
            chats.append(&row);
        }
        for session in &topic.sessions {
            chats.append(&topic_chat(app, session, missing.contains(&session.key)));
        }
        root.append(&chats);
    }
    root
}

/// One of a project's chats: opens it here, or says it is not on this
/// computer.
fn topic_chat(app: &App, session: &ProjectSession, missing: bool) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("topic-chat");
    widgets::action_cursor(&button);
    let row = hbox(8, &[]);
    widgets::pad(&row, 6, None, None);
    let badge = widgets::agent_badge(&session.source, 16);
    badge.set_valign(gtk::Align::Start);
    row.append(&badge);
    let words = vbox(2, &[]);
    words.set_hexpand(true);
    words.append(&text(&session.title, &["caption", "row-title"]).ellipsized());
    let reason = text(
        if missing {
            HOME_NOT_ON_THIS_COMPUTER
        } else {
            &session.reason
        },
        &["caption", "secondary"],
    )
    .wrapped();
    reason.set_lines(2);
    reason.set_ellipsize(gtk::pango::EllipsizeMode::End);
    words.append(&reason);
    row.append(&words);
    if session.state == SkipWorkState::NeedsYou {
        let warning = widgets::icon("dialog-warning-symbolic", 11);
        warning.add_css_class("warn");
        warning.set_valign(gtk::Align::Start);
        row.append(&warning);
    }
    button.set_child(Some(&row));
    widgets::name(&button, &session.title);
    let session = session.clone();
    let open = app.on(move |app| {
        let found = app.open_project_session(&session);
        let changed = app.update_state(|state| {
            let missing = &mut state.workspace.missing;
            if found {
                missing.remove(&session.key)
            } else {
                missing.insert(session.key.clone())
            }
        });
        if changed {
            app.render_topics();
        }
    });
    button.connect_clicked(move |_| open());
    button
}

impl App {
    /// Redraws whichever list of topics is shown.
    pub(in crate::ui) fn render_topics(&self) {
        match self.page() {
            Page::Home => self.render_home(),
            Page::Sessions => self.render_agent_chats(),
            _ => {}
        }
    }
}
