//! One of the pipeline's work groups, as Sessions' Topics lists it: its
//! summary, whether it was suggested or is finished, its pull requests, its
//! sessions and how many are active, and the requests still open. Opens to
//! its sessions, indented under the session that spawned them, each of
//! which opens here. The Mac's `WorkGroupTopicRow.swift` is the reference,
//! word for word; the words are `models/work_groups.rs`'s.
//!
//! The groups are desktop-core's `work_groups.read`, read as the signed-in
//! person on entering Topics, whenever Sessions is shown or refreshed with
//! Topics chosen, and every minute while Topics stays open, so new work and
//! withdrawn access show without reopening it. Topics lists them only when
//! that read
//! succeeded for this person and workspace; unavailable, refused or
//! inconsistent, it lists Skip's projects (`home.rs`) and never anything
//! wider.

use super::app::App;
use super::state::{Page, WorkGroupTopicsData};
use super::widgets::{self, clear, hbox, text, vbox, Color, Dot, LabelStyle};
use crate::models::{
    work_group_active, work_group_open_requests, work_group_sessions, TopicsSource, WorkGroupNode,
    WorkGroupState, WorkGroupTopic, HOME_NOT_ON_THIS_COMPUTER, TOPICS_FROM_PIPELINE_EMPTY,
    TOPICS_NO_MATCH, WORK_GROUP_COMPLETED, WORK_GROUP_SUGGESTED,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::RefCell;
use std::time::Duration;

/// How often a shown topic's presence is checked again, so it lapses at
/// its expiry without another read; the Mac's 30 seconds.
const PRESENCE_EVERY: Duration = Duration::from_secs(30);
/// How often open Topics reads the work groups again; the Mac's minute.
const READ_EVERY: Duration = Duration::from_secs(60);
/// The deepest a spawned session is indented, and by how much a level.
const DEEPEST: usize = 6;
const INDENT: i32 = 14;

impl App {
    /// Reads what Topics lists from when Sessions is shown: the work groups,
    /// and Skip's projects once when none were read.
    pub(in crate::ui) fn refresh_topic_sources(&self) {
        self.refresh_work_groups();
    }

    /// Reads the work groups again while Topics is chosen. An outage keeps
    /// what is shown; an unavailable or refused read, or pages that do not
    /// agree, show Skip's projects instead. Another person or workspace
    /// starts over, and an answer for the last one is dropped.
    pub(in crate::ui) fn refresh_work_groups(&self) {
        if !self.agent_chats_topics() && !self.personal_work_reads() {
            return;
        }
        let identity = self.projects_identity();
        let workspace = self.with_state(|state| state.account().workspace_id.unwrap_or_default());
        let (dropped, reading) = self.update_state(|state| {
            let groups = &mut state.work_groups;
            let dropped = groups.identity != identity;
            if dropped {
                *groups = WorkGroupTopicsData {
                    identity: identity.clone(),
                    ..Default::default()
                };
            }
            (dropped, groups.reading)
        });
        if dropped {
            self.render_topics();
        }
        if workspace.is_empty() || reading {
            return;
        }
        // A core without the method has no work groups to read.
        if !self.bridge().offers(method::WorkGroupsRead::NAME) {
            if !self.update_state(|state| std::mem::replace(&mut state.work_groups.failed, true)) {
                self.render_topics();
            }
            return;
        }
        self.update_state(|state| state.work_groups.reading = true);
        self.call::<method::WorkGroupsRead>(NoParams {}, move |app, result| {
            let current = app.projects_identity();
            let changed = app.update_state(|state| {
                let groups = &mut state.work_groups;
                if groups.identity != identity {
                    // Another person's read is on its way, or will be.
                    return false;
                }
                groups.reading = false;
                if current != identity {
                    return false;
                }
                // An outage keeps Topics' topics; Your work says it can't
                // be read until a read succeeds.
                let Ok(answer) = result else {
                    return !std::mem::replace(&mut groups.failed, true);
                };
                let topics = WorkGroupTopic::from_answer(&answer, &workspace);
                let changed = groups.topics != topics
                    || groups.answer.as_ref() != Some(&answer)
                    || groups.failed;
                groups.topics = topics;
                groups.answer = Some(answer);
                groups.failed = false;
                changed
            });
            if changed {
                app.render_topics();
            }
        });
    }

    /// What Topics lists: work groups when they were read for the person
    /// signed in now, else Skip's projects.
    pub(in crate::ui) fn topics_source(&self) -> TopicsSource {
        let identity = self.projects_identity();
        self.with_state(|state| {
            let groups = &state.work_groups;
            TopicsSource::new(
                groups
                    .topics
                    .clone()
                    .filter(|_| groups.identity == identity && !groups.failed),
            )
        })
    }

    /// For as long as `panel` lives and Topics is open, checks the shown
    /// topics' presence every 30 seconds and reads the work groups again
    /// every minute.
    pub(in crate::ui) fn watch_work_groups(&self, panel: &gtk::Box) {
        let open = |app: &App| {
            app.page() == Page::Sessions && app.window().is_visible() && app.agent_chats_topics()
        };
        let (weak, root) = (self.downgrade(), panel.downgrade());
        glib::timeout_add_local(PRESENCE_EVERY, move || {
            let (Some(app), Some(_)) = (weak.upgrade(), root.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if open(&app) && app.with_state(|state| state.work_groups.topics.is_some()) {
                app.render_agent_chats();
            }
            glib::ControlFlow::Continue
        });
        let (weak, root) = (self.downgrade(), panel.downgrade());
        glib::timeout_add_local(READ_EVERY, move || {
            let (Some(app), Some(_)) = (weak.upgrade(), root.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if open(&app) && app.with_state(|state| state.connected()) {
                app.refresh_work_groups();
            }
            glib::ControlFlow::Continue
        });
    }

    /// Draws `topics`, the ones `search` matches, into `list`; `drawn` is
    /// what `list` was last drawn from.
    pub(in crate::ui) fn render_work_group_topics(
        &self,
        topics: &[WorkGroupTopic],
        search: &str,
        list: &gtk::Box,
        drawn: &RefCell<String>,
    ) {
        let now = chrono::Utc::now();
        let current: Vec<_> = topics.iter().map(|topic| topic.refreshed(now)).collect();
        let shown: Vec<&WorkGroupTopic> = current
            .iter()
            .filter(|topic| topic.matches(search))
            .collect();
        let (open, missing) = self.with_state(|state| {
            let groups = &state.work_groups;
            (groups.open.clone(), groups.missing.clone())
        });
        // Who is present now, by topic, in outline order.
        let present: Vec<Vec<bool>> = shown
            .iter()
            .map(|topic| {
                topic
                    .outline()
                    .iter()
                    .map(|(_, node)| node.is_present(now))
                    .collect()
            })
            .collect();
        let signature = format!("work-groups|{search}|{shown:?}|{open:?}|{missing:?}|{present:?}");
        if *drawn.borrow() == signature {
            return;
        }
        *drawn.borrow_mut() = signature;
        clear(list);
        if shown.is_empty() {
            let words = if search.is_empty() {
                TOPICS_FROM_PIPELINE_EMPTY
            } else {
                TOPICS_NO_MATCH
            };
            let empty = text(words, &["topic-meta"]).wrapped();
            super::zoom::margins(&empty, 8, 0, 8, 0);
            list.append(&empty);
            return;
        }
        for (topic, present) in shown.iter().zip(&present) {
            list.append(&work_group_row(
                self,
                topic,
                open.contains(&topic.id),
                missing.get(&topic.id).map(String::as_str),
                present,
            ));
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }

    /// Opens a session named by its harness and id, here: false when it is
    /// not on this computer.
    fn open_work_group_session(&self, node: &WorkGroupNode) -> bool {
        let session = &node.session;
        let qualified = format!("{}:{}", session.source, session.session_id);
        self.open_skip_session(Some(&qualified))
            || self.open_skip_session(Some(&session.session_id))
    }
}

/// The label under the Chats and Topics picker that says where the topics
/// come from.
pub(in crate::ui) fn source_label() -> gtk::Label {
    text("", &["caption", "secondary"])
}

/// One work group: `present` says which of its sessions are present now,
/// in outline order, and `missing` which one was found not to be here.
fn work_group_row(
    app: &App,
    topic: &WorkGroupTopic,
    open: bool,
    missing: Option<&str>,
    present: &[bool],
) -> gtk::Box {
    let root = vbox(0, &["topic-row"]);
    let header = gtk::Button::new();
    header.add_css_class("flat");
    header.add_css_class("topic-header");
    widgets::action_cursor(&header);
    let content = work_group_header(topic, present);
    header.set_child(Some(&content));
    widgets::name(
        &header,
        &format!(
            "{}, {}",
            topic.label,
            if open { "Expanded" } else { "Collapsed" }
        ),
    );
    header.set_widget_name(&format!("work-group {}", topic.id));
    let id = topic.id.clone();
    let toggle = app.on(move |app| {
        app.update_state(|state| {
            let open = &mut state.work_groups.open;
            if !open.remove(&id) {
                open.insert(id.clone());
            }
        });
        app.render_topics();
    });
    header.connect_clicked(move |_| toggle());
    root.append(&header);

    if open {
        let sessions = vbox(2, &[]);
        widgets::pad(&sessions, 0, Some(14), Some(12));
        for ((depth, node), present) in topic.outline().into_iter().zip(present) {
            sessions.append(&work_group_session(
                app,
                &topic.id,
                node,
                depth,
                *present,
                missing == Some(node.session.key().as_str()),
            ));
        }
        root.append(&sessions);
    }
    root
}

/// A work group's summary, tags, pull requests, sessions, how many are
/// active (`present`, in outline order) and the requests still open:
/// Topics' row header and Home's Your work card header. The Mac's
/// `WorkGroupTopicHeader` draws the same.
pub(in crate::ui) fn work_group_header(topic: &WorkGroupTopic, present: &[bool]) -> gtk::Box {
    let topic = topic.refreshed(chrono::Utc::now());
    let content = vbox(6, &[]);
    widgets::pad(&content, 14, None, None);

    let top = hbox(6, &[]);
    let label = text(&topic.label, &["row-title", "topic-title"]).wrapped();
    label.set_lines(2);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_hexpand(true);
    top.append(&label);
    if topic.suggested {
        top.append(&tag(WORK_GROUP_SUGGESTED));
    }
    if topic.state == WorkGroupState::Completed {
        top.append(&tag(WORK_GROUP_COMPLETED));
    }
    content.append(&top);

    if !topic.generated_summary.is_empty() {
        content.append(&text(&topic.generated_summary, &["secondary"]).wrapped());
    }

    if !topic.pull_requests.is_empty() {
        let pulls: Vec<String> = topic.pull_requests.iter().map(|pull| pull.text()).collect();
        let line = hbox(4, &[]);
        line.append(&widgets::glyph("arrow.triangle.branch", 12, "secondary"));
        line.append(&text(&pulls.join(", "), &["topic-meta"]).ellipsized());
        content.append(&line);
    }

    let line = hbox(6, &[]);
    line.append(&text(
        &work_group_sessions(topic.member_count),
        &["topic-meta"],
    ));
    let active = present.iter().filter(|present| **present).count();
    if active > 0 {
        line.append(&Dot::colored(7, Color::Green).widget);
        line.append(&text(&work_group_active(active), &["topic-meta"]));
    }
    line.append(&widgets::spacer());
    if topic.open_requests > 0 {
        let requests = work_group_open_requests(topic.open_requests);
        let warning = hbox(4, &["warn"]);
        warning.append(&widgets::icon("dialog-warning-symbolic", 12));
        warning.append(&text(
            &topic.open_requests.to_string(),
            &["topic-meta", "topic-requests", "warn"],
        ));
        warning.set_tooltip_text(Some(&requests));
        widgets::name(&warning, &requests);
        line.append(&warning);
    }
    content.append(&line);

    content
}

/// One of a work group's sessions, `depth` spawns down, with `note` under
/// its name when there is one to say. The Mac's `WorkGroupSessionLabel`
/// draws the same.
pub(in crate::ui) fn work_group_session_content(
    node: &WorkGroupNode,
    depth: usize,
    present: bool,
    note: Option<&str>,
) -> gtk::Box {
    let row = hbox(8, &[]);
    let indent = INDENT * depth.min(DEEPEST) as i32;
    super::zoom::margins(&row, 6, 6, 6, 6 + indent);
    let badge = widgets::agent_badge(&node.session.source, 16);
    badge.set_valign(gtk::Align::Start);
    row.append(&badge);
    let words = vbox(2, &[]);
    words.set_hexpand(true);
    words.append(&text(&node.name, &["caption", "row-title"]).ellipsized());
    if let Some(note) = note {
        words.append(&text(note, &["caption", "secondary"]).wrapped());
    }
    row.append(&words);
    if present {
        let dot = Dot::colored(7, Color::Green);
        dot.widget.set_valign(gtk::Align::Start);
        let active = work_group_active(1);
        dot.widget.set_tooltip_text(Some(&active));
        widgets::name(&dot.widget, &active);
        row.append(&dot.widget);
    }
    row
}

/// Suggested, Completed: a word in an outlined capsule.
fn tag(words: &str) -> gtk::Label {
    let tag = text(words, &["topic-tag"]);
    tag.set_valign(gtk::Align::Start);
    tag
}

/// One of a work group's sessions, `depth` spawns down: opens it here, or
/// says it is not on this computer.
pub(in crate::ui) fn work_group_session(
    app: &App,
    topic: &str,
    node: &WorkGroupNode,
    depth: usize,
    present: bool,
    missing: bool,
) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("topic-chat");
    widgets::action_cursor(&button);
    let note = missing.then_some(HOME_NOT_ON_THIS_COMPUTER);
    let row = work_group_session_content(node, depth, present, note);
    button.set_child(Some(&row));
    widgets::name(&button, &node.name);
    button.set_widget_name(&format!("work-group-session {}", node.session.key()));
    let (topic, node) = (topic.to_string(), node.clone());
    let open = app.on(move |app| {
        let found = app.open_work_group_session(&node);
        let key = node.session.key();
        let changed = app.update_state(|state| {
            let missing = &mut state.work_groups.missing;
            if found {
                missing.remove(&topic).is_some()
            } else {
                missing.insert(topic.clone(), key.clone()).as_ref() != Some(&key)
            }
        });
        if changed {
            app.render_topics();
        }
    });
    button.connect_clicked(move |_| open());
    button
}
