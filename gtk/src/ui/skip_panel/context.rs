//! The Orchestrator + and @ context picker. References stay visible and
//! editable in the draft and use source-qualified session identities.
use super::input::Input;
use crate::ui::{
    app::App,
    widgets::{self, text, vbox, LabelStyle},
};
use gtk4::{self as gtk, prelude::*};

pub(super) fn button(app: &App, entry: &Input) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.add_css_class("flat");
    button.set_always_show_arrow(false);
    button.set_child(Some(&widgets::icon("list-add-symbolic", 18)));
    widgets::name(&button, "Add context");
    let popover = gtk::Popover::new();
    button.set_popover(Some(&popover));
    let weak = app.downgrade();
    let input = entry.clone();
    popover.connect_show(move |pop| {
        if let Some(app) = weak.upgrade() {
            if !app.skip_enabled() {
                pop.popdown();
                return;
            }
            categories(&app, pop, &input);
            app.refresh_work_groups();
        }
    });
    let pop = popover.clone();
    entry.connect_changed(move |entry| {
        let value = entry.text();
        if value == "@" || value.ends_with(" @") || value.ends_with("\n@") {
            pop.popup();
        }
    });
    button
}

fn categories(app: &App, pop: &gtk::Popover, entry: &Input) {
    let identity = app.projects_identity();
    let generation = app.with_state(|state| state.generation);
    let content = vbox(6, &[]);
    widgets::pad(&content, 14, None, None);
    crate::ui::zoom::size(&content, 300, -1);
    content.append(&text("Ask about", &["caption", "secondary"]));
    for (kind, detail) in [
        ("Task", "One task and its agents"),
        ("Person", "Only one person's agents"),
        ("Agent", "One agent's sessions"),
        ("Session", "One of the latest sessions"),
        ("Time", "Today, this week or this month"),
    ] {
        let choice = gtk::Button::new();
        choice.add_css_class("flat");
        let words = vbox(3, &[]);
        words.append(&text(kind, &["row-title"]));
        words.append(&text(detail, &["caption", "secondary"]));
        choice.set_child(Some(&words));
        let (app, pop, entry) = (app.clone(), pop.clone(), entry.clone());
        let identity = identity.clone();
        choice.connect_clicked(move |_| {
            if current(&app, &identity, generation) {
                choices(&app, &pop, &entry, kind);
            } else {
                pop.popdown();
            }
        });
        content.append(&choice);
    }
    pop.set_child(Some(&content));
}

fn choices(app: &App, pop: &gtk::Popover, entry: &Input, kind: &'static str) {
    let identity = app.projects_identity();
    let generation = app.with_state(|state| state.generation);
    let content = vbox(10, &[]);
    widgets::pad(&content, 14, None, None);
    crate::ui::zoom::size(&content, 300, -1);
    let back = widgets::button(&format!("‹ {kind}"), &["flat"], {
        let (app, pop, entry) = (app.clone(), pop.clone(), entry.clone());
        let identity = identity.clone();
        move || {
            if current(&app, &identity, generation) {
                categories(&app, &pop, &entry)
            } else {
                pop.popdown()
            }
        }
    });
    content.append(&back);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&format!("Search {}", kind.to_lowercase())));
    content.append(&search);
    let list = vbox(4, &[]);
    let scroll = widgets::scrolled(&list);
    scroll.set_min_content_height(120);
    scroll.set_max_content_height(300);
    content.append(&scroll);
    let values = references(app, kind);
    let evidence_keys: Vec<_> = visible_sessions(app).iter().map(|row| row.key()).collect();
    if values.is_empty() {
        list.append(&text(
            &format!("No {} context available.", kind.to_lowercase()),
            &["caption", "secondary"],
        ));
    }
    for (title, detail, reference) in values {
        let choice = gtk::Button::new();
        choice.add_css_class("flat");
        let words = vbox(3, &[]);
        words.append(&text(&title, &["row-title"]).ellipsized());
        if !detail.is_empty() {
            words.append(&text(&detail, &["caption", "secondary"]).ellipsized());
        }
        choice.set_child(Some(&words));
        let (entry, pop, app) = (entry.clone(), pop.clone(), app.clone());
        let identity = identity.clone();
        let label = format!("{title} {detail}").to_lowercase();
        let evidence_keys = evidence_keys.clone();
        choice.connect_clicked(move |_| {
            if !current(&app, &identity, generation) {
                pop.popdown();
                return;
            }
            if entry.text().ends_with('@') {
                let mut text = entry.text().to_string();
                text.pop();
                entry.set_text(&text);
            }
            if let Some(shell) = app.shell() {
                shell
                    .skip
                    .captured_context
                    .borrow_mut()
                    .insert(reference.clone(), detail.clone());
                shell
                    .skip
                    .captured_session_keys
                    .borrow_mut()
                    .insert(reference.clone(), evidence_keys.clone());
                let mut scopes = shell.skip.scopes.borrow_mut();
                if !scopes.iter().any(|scope| scope.reference == reference) {
                    scopes.push(crate::models::OrchestratorScope {
                        kind: kind.into(),
                        title: title.clone(),
                        reference: reference.clone(),
                    });
                }
            }
            app.render_skip_composer();
            pop.popdown();
            entry.grab_focus();
        });
        let button = choice.clone();
        search.connect_search_changed(move |search| {
            button.set_visible(label.contains(&search.text().to_lowercase()))
        });
        list.append(&choice);
    }
    pop.set_child(Some(&content));
}

fn current(app: &App, identity: &str, generation: u64) -> bool {
    app.skip_enabled()
        && app.projects_identity() == identity
        && app.with_state(|state| state.generation == generation)
}

fn references(app: &App, kind: &str) -> Vec<(String, String, String)> {
    let visible = visible_sessions(app);
    let now = chrono::Utc::now();
    match kind {
        "Task" => {
            if let crate::models::TopicsSource::WorkGroups(groups) = app.topics_source() {
                return groups
                    .iter()
                    .filter_map(|group| {
                        crate::models::orchestrator_task_evidence(group, &visible, now)
                    })
                    .map(|(scope, detail)| (scope.title, detail, scope.reference))
                    .collect();
            }
            Vec::new()
        }
        "Agent" | "Person" => app.with_state(|state| {
            let mut agents: Vec<_> = state
                .roster
                .iter()
                .filter(|agent| agent.kind == if kind == "Person" { "human" } else { "agent" })
                .collect();
            agents.sort_by_key(|agent| agent.name.to_lowercase());
            agents
                .into_iter()
                .map(|agent| {
                    (
                        agent.name.clone(),
                        format!(
                            "{}\n{}",
                            agent.description,
                            crate::models::orchestrator_metadata(
                                &crate::models::orchestrator_roster_rows(
                                    agent,
                                    &state.roster,
                                    &visible
                                ),
                                None,
                                now
                            )
                        ),
                        format!(
                            "[{kind}: @{}]",
                            agent.address.as_ref().unwrap_or(&agent.name)
                        ),
                    )
                })
                .collect()
        }),
        "Session" => visible
            .into_iter()
            .take(200)
            .map(|row| {
                let title = row.title();
                let reference = format!(
                    "[Session: {title}; source: {}; id: {}]",
                    row.source(),
                    row.session_id()
                );
                (
                    title,
                    crate::models::skip_session_page(&row, &[]).text,
                    reference,
                )
            })
            .collect(),
        _ => ["Today", "This week", "This month"]
            .into_iter()
            .map(|time| {
                (
                    time.into(),
                    crate::models::orchestrator_metadata(&visible, Some(time), now),
                    format!("[Time: {time}]"),
                )
            })
            .collect(),
    }
}

pub(super) fn visible_sessions(app: &App) -> Vec<crate::models::LocalSessionRow> {
    let keys = app
        .shell()
        .map(|shell| shell.agent_chats.row_keys())
        .unwrap_or_default();
    app.session_rows()
        .into_iter()
        .filter(|row| keys.contains(&row.key()) && !app.session_hidden(&row.key()))
        .take(60)
        .collect()
}

pub(super) fn task_evidence(
    app: &App,
    scope: &crate::models::OrchestratorScope,
) -> (crate::models::OrchestratorScope, String) {
    if let Some(id) = scope.reference.strip_prefix("work-group:") {
        if let crate::models::TopicsSource::WorkGroups(groups) = app.topics_source() {
            if let Some(group) = groups.iter().find(|group| group.id == id) {
                if let Some(current) = crate::models::orchestrator_task_evidence(
                    group,
                    &visible_sessions(app),
                    chrono::Utc::now(),
                ) {
                    return current;
                }
            }
        }
    }
    (crate::models::OrchestratorScope { kind: "Task".into(), title: "Unavailable task".into(), reference: scope.reference.clone() }, "No current owner-qualified task evidence is available. Reference only; the task may have expired or become unavailable.".into())
}
