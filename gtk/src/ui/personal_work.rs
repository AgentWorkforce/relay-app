//! Home's Your work, under the current work: the work groups attested as
//! the person's (`models/personal_work.rs`), read-only and always open,
//! every session listed and opening here only when it is on this computer.
//! The Mac's `HomePersonalWork` in `HomePage.swift` is the reference, word
//! for word. Nothing is read for it until the work groups are attested as
//! the person's, which the core does not do today.
//!
//! Your work is a beta feature (`docs/beta-features.md`): a stable build
//! neither reads nor shows it.

use super::app::App;
use super::home::{reading, HomePage};
use super::state::Page;
use super::widgets::{self, clear, text, vbox, LabelStyle};
use super::work_group_topics::{work_group_header, work_group_session_content};
use crate::models::{
    personal_work_view, PersonalWorkChat, PersonalWorkChats, PersonalWorkLocalSession,
    PersonalWorkRead, PersonalWorkTopic, PersonalWorkView, WorkGroupsScope, HOME_NOT_ON_THIS_COMPUTER,
    PERSONAL_WORK_EMPTY, PERSONAL_WORK_OWNER_NOT_ATTESTED, PERSONAL_WORK_READING,
    PERSONAL_WORK_TITLE, PERSONAL_WORK_UNAVAILABLE_READ, PERSONAL_WORK_UNAVAILABLE_SCOPE,
};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    // Your work.

    /// Whether Home reads the work groups for Your work: only in a beta
    /// build, while Home is shown and they are attested as the person's.
    pub(in crate::ui) fn personal_work_reads(&self) -> bool {
        crate::beta_features::enabled()
            && self.page() == Page::Home
            && self.with_state(|state| state.work_groups_scope == Some(WorkGroupsScope::Person))
    }

    /// Reads the work groups for Your work, only when they are attested as
    /// the person's; the core attests none today, so nothing is read.
    pub(in crate::ui) fn refresh_personal_work(&self) {
        if self.personal_work_reads() {
            self.refresh_work_groups();
        }
    }

    /// Home's Your work, from the work groups as last read, this
    /// computer's sessions and the roster (`models/personal_work.rs`).
    pub(in crate::ui) fn personal_work(&self) -> PersonalWorkView {
        let identity = self.projects_identity();
        let (scope, answer, failed, read_for, workspace) = self.with_state(|state| {
            (
                state.work_groups_scope,
                state.work_groups.answer.clone(),
                state.work_groups.failed,
                state.work_groups.identity.clone(),
                state.account().workspace_id.unwrap_or_default(),
            )
        });
        let read = PersonalWorkRead {
            scope,
            answer: answer.as_ref(),
            failed,
            work_groups_identity: &read_for,
            identity: &identity,
            workspace: &workspace,
        };
        personal_work_view(&read, || {
            let local: Vec<_> = self
                .local_session_rows()
                .iter()
                .map(|row| PersonalWorkLocalSession {
                    source: row.source().to_string(),
                    session_id: row.session_id(),
                    row: row.key(),
                })
                .collect();
            let roster = self.with_state(|state| state.roster.clone());
            PersonalWorkChats::new(&local, &roster)
        })
    }

    /// Draws Your work under the current work.
    pub(in crate::ui) fn render_personal_work(&self, home: &HomePage) {
        home.personal_work.set_visible(crate::beta_features::enabled());
        if !crate::beta_features::enabled() {
            return;
        }
        let view = self.personal_work();
        let missing = self.with_state(|state| state.work_groups.personal_missing.clone());
        let now = chrono::Utc::now();
        let present: Vec<Vec<bool>> = match &view {
            PersonalWorkView::Ok(topics) => topics
                .iter()
                .map(|work| {
                    work.sessions
                        .iter()
                        .map(|s| s.node.is_present(now))
                        .collect()
                })
                .collect(),
            _ => Vec::new(),
        };
        let signature = format!("{view:?}|{missing:?}|{present:?}");
        if *home.personal_drawn.borrow() == signature {
            return;
        }
        *home.personal_drawn.borrow_mut() = signature;
        let section = &home.personal_work;
        clear(section);
        section.append(&text(PERSONAL_WORK_TITLE, &["home-section-title"]));
        let note = |words: &str| text(words, &["caption", "secondary"]).wrapped();
        match view {
            PersonalWorkView::Reading => section.append(&reading(PERSONAL_WORK_READING)),
            PersonalWorkView::UnavailableScope => {
                section.append(&note(PERSONAL_WORK_UNAVAILABLE_SCOPE))
            }
            PersonalWorkView::UnavailableRead => {
                section.append(&note(PERSONAL_WORK_UNAVAILABLE_READ))
            }
            PersonalWorkView::Ok(topics) if topics.is_empty() => {
                section.append(&note(PERSONAL_WORK_EMPTY))
            }
            PersonalWorkView::Ok(topics) => {
                let card = vbox(0, &["home-card"]);
                for (index, (work, present)) in topics.iter().zip(&present).enumerate() {
                    if index > 0 {
                        card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                    }
                    card.append(&personal_work_card(self, work, present, missing.as_deref()));
                }
                section.append(&card);
            }
        }
    }
}

/// One work group in Your work: its header, then every session, always
/// open. A session on this computer opens here; any other is listed with
/// why it does not open.
fn personal_work_card(
    app: &App,
    work: &PersonalWorkTopic,
    present: &[bool],
    missing: Option<&str>,
) -> gtk::Box {
    let root = vbox(0, &["topic-row"]);
    let header = work_group_header(&work.topic, present);
    header.set_widget_name(&format!("personal-work {}", work.topic.id));
    root.append(&header);
    let sessions = vbox(2, &[]);
    widgets::pad(&sessions, 0, Some(14), Some(12));
    for (session, present) in work.sessions.iter().zip(present) {
        let key = format!("{}|{}", work.topic.id, session.node.session.key());
        match &session.chat {
            PersonalWorkChat::Local { row } => {
                let note = (missing == Some(key.as_str())).then_some(HOME_NOT_ON_THIS_COMPUTER);
                let button = gtk::Button::new();
                button.add_css_class("flat");
                button.add_css_class("topic-chat");
                widgets::action_cursor(&button);
                button.set_child(Some(&work_group_session_content(
                    &session.node,
                    session.depth,
                    *present,
                    note,
                )));
                widgets::name(&button, &session.node.name);
                button.set_widget_name(&format!(
                    "personal-work-session {}",
                    session.node.session.key()
                ));
                let row = row.clone();
                let open = app.on(move |app| {
                    let found = app.open_skip_session(Some(&row));
                    let gone = (!found).then(|| key.clone());
                    let changed = app.update_state(|state| {
                        let missing = &mut state.work_groups.personal_missing;
                        let changed = *missing != gone;
                        *missing = gone;
                        changed
                    });
                    if changed {
                        app.render_home();
                    }
                });
                button.connect_clicked(move |_| open());
                sessions.append(&button);
            }
            PersonalWorkChat::None(_) => {
                let row = work_group_session_content(
                    &session.node,
                    session.depth,
                    *present,
                    Some(PERSONAL_WORK_OWNER_NOT_ATTESTED),
                );
                row.set_widget_name(&format!(
                    "personal-work-session {}",
                    session.node.session.key()
                ));
                widgets::name(
                    &row,
                    &format!(
                        "{}, {}",
                        session.node.name, PERSONAL_WORK_OWNER_NOT_ATTESTED
                    ),
                );
                sessions.append(&row);
            }
        }
    }
    root.append(&sessions);
    root
}
