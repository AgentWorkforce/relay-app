//! The Orchestrator + and @ context menu: a card under the composer with
//! "Ask about" and the kinds, then one kind's options. A choice becomes a
//! chip above the draft; references stay visible and editable in the draft
//! and use source-qualified session identities. The Mac's `AskContextTray`
//! (`OrchestratorContext.swift`).
use super::input::Input;
use crate::models::{HOME_ADD_CONTEXT, HOME_ASK_ABOUT};
use crate::ui::{
    app::App,
    widgets::{self, clear, hbox, text, vbox, LabelStyle},
};
use gtk4::{self as gtk, prelude::*};

/// What the menu can narrow a question to, with what each means.
pub(super) const KINDS: [(&str, &str); 5] = [
    ("Task", "One task and its agents"),
    ("Person", "Only one person's agents"),
    ("Agent", "One agent's sessions"),
    ("Session", "One of the latest sessions"),
    ("Time", "Today, this week or this month"),
];

/// A chosen context's icon, by its `OrchestratorScope::kind`. The Mac's
/// `AskContextKind.icon(forScope:)`.
pub(super) fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "Task" => "view-list-symbolic",
        "Person" => "avatar-default-symbolic",
        "Agent" => "system-run-symbolic",
        "Session" | "Sessions" => "utilities-terminal-symbolic",
        "Time" => "x-office-calendar-symbolic",
        "Machines" => "computer-symbolic",
        _ => "starred-symbolic",
    }
}

/// The + (an × while the menu is open) and the menu it opens. The panel
/// places the menu: under the composer before anything is asked, over it
/// once a conversation has started.
pub(super) fn build(app: &App, entry: &Input) -> (gtk::Button, gtk::Box) {
    let tray = vbox(0, &["ask-tray"]);
    tray.set_visible(false);
    widgets::name(&tray, HOME_ASK_ABOUT);
    let plus = widgets::icon_button(
        "list-add-symbolic",
        HOME_ADD_CONTEXT,
        &["flat", "ask-plus"],
        || {},
    );
    plus.set_child(Some(&widgets::icon("list-add-symbolic", 16)));
    widgets::expanded(&plus, false);
    let weak = app.downgrade();
    let (menu, input) = (tray.clone(), entry.clone());
    plus.connect_clicked(move |plus| {
        if let Some(app) = weak.upgrade() {
            if menu.is_visible() {
                close(&app, &menu, plus);
            } else {
                open(&app, &menu, plus, &input);
            }
        }
    });
    let weak = app.downgrade();
    let (menu, button) = (tray.clone(), plus.clone());
    entry.connect_changed(move |entry| {
        let value = entry.text();
        if value == "@" || value.ends_with(" @") || value.ends_with("\n@") {
            if let Some(app) = weak.upgrade() {
                open(&app, &menu, &button, entry);
            }
        }
    });
    // Escape closes the menu, from the draft or from the menu itself.
    for widget in [
        entry.view.clone().upcast::<gtk::Widget>(),
        tray.clone().upcast(),
    ] {
        let keys = gtk::EventControllerKey::new();
        let weak = app.downgrade();
        let (menu, button) = (tray.clone(), plus.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape && menu.is_visible() {
                if let Some(app) = weak.upgrade() {
                    close(&app, &menu, &button);
                }
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
        widget.add_controller(keys);
    }
    (plus, tray)
}

fn open(app: &App, tray: &gtk::Box, plus: &gtk::Button, entry: &Input) {
    if !app.skip_enabled() {
        return;
    }
    categories(app, tray, plus, entry);
    tray.set_visible(true);
    plus.add_css_class("open");
    widgets::expanded(plus, true);
    app.place_skip_tray();
    app.refresh_work_groups();
}

pub(super) fn close(app: &App, tray: &gtk::Box, plus: &gtk::Button) {
    tray.set_visible(false);
    clear(tray);
    plus.remove_css_class("open");
    widgets::expanded(plus, false);
    app.place_skip_tray();
}

/// A menu row: `icon` (if any), the name, a muted hint, and `trailing`.
fn row(icon: Option<&str>, name: &str, hint: &str, trailing: Option<&str>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("ask-row");
    widgets::action_cursor(&button);
    let content = hbox(10, &[]);
    if let Some(icon) = icon {
        let image = widgets::icon(icon, 16);
        image.add_css_class("ask-muted");
        content.append(&image);
    }
    content.append(&text(name, &["ask-row-name"]).ellipsized());
    let hint = text(hint, &["ask-row-hint"]).ellipsized();
    hint.set_hexpand(true);
    hint.set_xalign(0.0);
    content.append(&hint);
    if let Some(trailing) = trailing {
        let image = widgets::icon(trailing, 14);
        image.add_css_class(if trailing == "object-select-symbolic" {
            "ask-check"
        } else {
            "ask-muted"
        });
        content.append(&image);
    }
    button.set_child(Some(&content));
    let spoken = if hint.text().is_empty() {
        name.to_string()
    } else {
        format!("{name}: {}", hint.text())
    };
    widgets::name(&button, &spoken);
    button
}

fn categories(app: &App, tray: &gtk::Box, plus: &gtk::Button, entry: &Input) {
    let identity = app.projects_identity();
    let generation = app.with_state(|state| state.generation);
    clear(tray);
    let title = text(HOME_ASK_ABOUT, &["ask-tray-title"]);
    title.set_xalign(0.0);
    tray.append(&title);
    for (kind, detail) in KINDS {
        let choice = row(
            Some(kind_icon(kind)),
            kind,
            detail,
            Some("go-next-symbolic"),
        );
        tray.append(&choice);
        let (app, tray, plus, entry) = (app.clone(), tray.clone(), plus.clone(), entry.clone());
        let identity = identity.clone();
        choice.connect_clicked(move |_| {
            if current(&app, &identity, generation) {
                choices(&app, &tray, &plus, &entry, kind);
            } else {
                close(&app, &tray, &plus);
            }
        });
    }
}

fn choices(app: &App, tray: &gtk::Box, plus: &gtk::Button, entry: &Input, kind: &'static str) {
    let identity = app.projects_identity();
    let generation = app.with_state(|state| state.generation);
    clear(tray);
    let back = gtk::Button::new();
    back.add_css_class("flat");
    back.add_css_class("ask-back");
    widgets::action_cursor(&back);
    let words = hbox(4, &[]);
    words.append(&widgets::icon("go-previous-symbolic", 12));
    words.append(&text(kind, &[]));
    back.set_child(Some(&words));
    back.set_halign(gtk::Align::Start);
    widgets::name(&back, "Back to Ask about");
    {
        let (app, tray, plus, entry) = (app.clone(), tray.clone(), plus.clone(), entry.clone());
        let identity = identity.clone();
        back.connect_clicked(move |_| {
            if current(&app, &identity, generation) {
                categories(&app, &tray, &plus, &entry)
            } else {
                close(&app, &tray, &plus)
            }
        });
    }
    tray.append(&back);
    let values = references(app, kind);
    let search = gtk::SearchEntry::new();
    search.add_css_class("ask-search");
    search.set_placeholder_text(Some(&format!("Search {}", kind.to_lowercase())));
    // Only long lists get a search field, as on the Mac.
    search.set_visible(values.len() > 8);
    tray.append(&search);
    let list = vbox(0, &[]);
    let scroll = widgets::scrolled(&list);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(300);
    tray.append(&scroll);
    let empty = text(
        &format!("No {} context available.", kind.to_lowercase()),
        &["ask-tray-empty"],
    );
    empty.set_xalign(0.0);
    empty.set_visible(values.is_empty());
    list.append(&empty);
    let picked: Vec<String> = app
        .shell()
        .map(|shell| {
            shell
                .skip
                .scopes
                .borrow()
                .iter()
                .map(|s| s.reference.clone())
                .collect()
        })
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (title, hint, detail, reference, evidence_keys) in values {
        let chosen = picked.contains(&reference);
        let choice = row(
            None,
            &title,
            &hint,
            chosen.then_some("object-select-symbolic"),
        );
        let (entry, tray, plus, app) = (entry.clone(), tray.clone(), plus.clone(), app.clone());
        let identity = identity.clone();
        let label = format!("{title} {hint}").to_lowercase();
        choice.connect_clicked(move |_| {
            if !current(&app, &identity, generation) {
                close(&app, &tray, &plus);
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
            close(&app, &tray, &plus);
            app.render_skip_composer();
            entry.grab_focus();
        });
        list.append(&choice);
        rows.push((choice, label));
    }
    let nothing = text("", &["ask-tray-empty"]);
    nothing.set_xalign(0.0);
    nothing.set_visible(false);
    list.append(&nothing);
    search.connect_search_changed(move |search| {
        let query = search.text().trim().to_lowercase();
        let mut any = false;
        for (button, label) in &rows {
            let shown = label.contains(&query);
            button.set_visible(shown);
            any |= shown;
        }
        nothing.set_text(&format!("Nothing called “{}”", search.text().trim()));
        nothing.set_visible(!rows.is_empty() && !any);
    });
}

fn current(app: &App, identity: &str, generation: u64) -> bool {
    app.skip_enabled()
        && app.projects_identity() == identity
        && app.with_state(|state| state.generation == generation)
}

/// Each option's name, its short hint, the evidence Skip is given, its
/// reference and the sessions that evidence names (none for a period or a
/// task, whose text is read again when the question is sent).
fn references(app: &App, kind: &str) -> Vec<(String, String, String, String, Vec<String>)> {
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
                    .map(|(scope, detail)| (scope.title, String::new(), detail, scope.reference, Vec::new()))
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
                    let rows =
                        crate::models::orchestrator_roster_rows(agent, &state.roster, &visible);
                    let shared = crate::models::orchestrator_roster_agents(agent, &state.roster)
                        .into_iter().filter_map(|agent| Some(format!("{}:{}", agent.provider.as_deref()?, agent.session_id.as_deref()?)));
                    (
                        agent.name.clone(),
                        if kind == "Agent" {
                            agent.provider.clone().unwrap_or_default()
                        } else {
                            String::new()
                        },
                        format!(
                            "{}\n{}",
                            agent.description,
                            crate::models::orchestrator_metadata(&rows, None, now)
                        ),
                        format!(
                            "[{kind}: @{}]",
                            agent.address.as_ref().unwrap_or(&agent.name)
                        ),
                        rows.iter().map(|row| row.key()).chain(shared).collect(),
                    )
                })
                .collect::<Vec<_>>()
        }).into_iter().map(|(name, hint, detail, reference, mut keys): (_, _, _, _, Vec<String>)| {
            keys.retain(|key| !app.session_hidden(key));
            (name, hint, detail, reference, keys)
        }).collect(),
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
                let agent = row
                    .relay
                    .as_ref()
                    .and_then(|relay| relay.registration.as_ref())
                    .map(|registration| {
                        format!(
                            "@{}",
                            crate::models::agent_display_name(
                                &registration.name,
                                registration.alias.as_deref()
                            )
                        )
                    });
                let hint = [Some(row.source().to_string()), agent]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                (
                    title,
                    hint,
                    crate::models::skip_session_page(&row, &[]).text,
                    reference,
                    vec![row.key()],
                )
            })
            .collect(),
        _ => ["Today", "This week", "This month"]
            .into_iter()
            .map(|time| {
                (
                    time.into(),
                    String::new(),
                    crate::models::orchestrator_metadata(&visible, Some(time), now),
                    format!("[Time: {time}]"),
                    Vec::new(),
                )
            })
            .collect(),
    }
}

pub(super) fn visible_sessions(app: &App) -> Vec<crate::models::LocalSessionRow> {
    app.local_session_rows()
        .into_iter()
        .filter(|row| !app.session_hidden(&row.key()))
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
