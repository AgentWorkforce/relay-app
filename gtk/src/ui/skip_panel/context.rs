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
        choice.connect_clicked(move |_| choices(&app, &pop, &entry, kind));
        content.append(&choice);
    }
    pop.set_child(Some(&content));
}

fn choices(app: &App, pop: &gtk::Popover, entry: &Input, kind: &'static str) {
    let content = vbox(10, &[]);
    widgets::pad(&content, 14, None, None);
    crate::ui::zoom::size(&content, 300, -1);
    let back = widgets::button(&format!("‹ {kind}"), &["flat"], {
        let (app, pop, entry) = (app.clone(), pop.clone(), entry.clone());
        move || categories(&app, &pop, &entry)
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
        let label = format!("{title} {detail}").to_lowercase();
        choice.connect_clicked(move |_| {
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

fn references(app: &App, kind: &str) -> Vec<(String, String, String)> {
    match kind {
        "Task" => {
            if let crate::models::TopicsSource::WorkGroups(groups) = app.topics_source() {
                if !groups.is_empty() {
                    return groups
                        .into_iter()
                        .map(|group| {
                            let reference = format!("[Task: {}; group: {}]", group.label, group.id);
                            (
                                group.label,
                                format!(
                                    "{}\n{}",
                                    crate::models::work_group_sessions(group.member_count),
                                    group
                                        .members
                                        .iter()
                                        .flat_map(|member| member.flattened())
                                        .take(60)
                                        .map(|member| format!(
                                            "{} [{}]",
                                            member.name,
                                            member.session.key()
                                        ))
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                ),
                                reference,
                            )
                        })
                        .collect();
                }
            }
            app.with_state(|state| state.workspace.topics())
                .into_iter()
                .map(|topic| {
                    let reference = format!("[Task: {}; project: {}]", topic.name, topic.id);
                    (topic.name, topic.summary, reference)
                })
                .collect()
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
                        agent.description.clone(),
                        format!(
                            "[{kind}: @{}]",
                            agent.address.as_ref().unwrap_or(&agent.name)
                        ),
                    )
                })
                .collect()
        }),
        "Session" => app
            .session_rows()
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
            .map(|time| (time.into(), String::new(), format!("[Time: {time}]")))
            .collect(),
    }
}
