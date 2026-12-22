//! Sessions table and Display, matching LocalSessionsView.swift.
mod appearance;
mod display;
mod rows;
use super::*;
use crate::models::{
    SessionActivityIndex, SessionColumn, SessionColumnLayout, SessionUploadState,
    SESSION_COLUMNS_KEY,
};
pub(super) use display::connect;
use rows::{append_row, append_thread_row};

pub(super) fn render(app: &App, panel: &AgentChatsPanel) {
    panel.ask_toggle.set_visible(app.skip_enabled());
    if !app.skip_enabled() {
        panel.ask_toggle.set_active(false);
    }
    panel
        .toolbar
        .set_visible(app.skip_enabled() && panel.ask_toggle.is_active());
    let all_rows = app.session_rows();
    let range = panel.pager.range(app, all_rows.len());
    panel.pager.render(app);
    let rows: Vec<_> = all_rows[range].to_vec();
    panel.available.set(all_rows.len());
    let grouping = app
        .shell()
        .map(|s| s.pages.sessions.grouping.get())
        .unwrap_or(5);
    let width = (panel.root.width() as f64 / crate::ui::zoom::current().factor()).round() as i32;
    let layout = app.session_columns().presented(width);
    let selection = app.with_state(|state| state.session_selection.clone());
    let groups = match app.topics_source() {
        TopicsSource::WorkGroups(groups) => TopicsSource::WorkGroups(
            groups
                .iter()
                .map(|group| group.refreshed(chrono::Utc::now()))
                .collect(),
        ),
        source => source,
    };
    let topics = app.with_state(|state| state.workspace.topics());
    let now = chrono::Utc::now();
    let statuses: Vec<_> = rows.iter().map(|row| activity(app, row)).collect();
    let uploads: Vec<_> = app.with_state(|state| {
        rows.iter()
            .map(|row| {
                (
                    row.upload
                        .as_ref()
                        .map(|upload| SessionUploadState::of(upload, state.status.as_ref())),
                    state.stopping.contains(&row.key()),
                )
            })
            .collect()
    });
    let presence = match &groups {
        TopicsSource::WorkGroups(groups) => groups
            .iter()
            .map(|group| {
                (
                    group.expires_at.is_some_and(|expiry| now >= expiry),
                    group
                        .outline()
                        .iter()
                        .map(|(_, node)| node.is_present(now))
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let signature = format!(
        "table|{:?}|{:?}|{uploads:?}|{presence:?}|{:?}|{:?}|{}|{}|{:?}|{}|{:?}|{selection:?}|{groups:?}|{topics:?}|{}",
        panel.collapsed.borrow(),
        statuses,
        app.session_view_configuration(),
        app.hidden_sessions(),
        all_rows.len(),
        app.projects_identity(),
        layout.value(),
        now.timestamp() / 60,
        crate::ui::zoom::current(),
        serde_json::to_string(&rows).unwrap_or_default()
    );
    rows::render_bulk(app, panel, &all_rows, &selection);
    if *panel.drawn.borrow() == signature {
        return;
    }
    *panel.drawn.borrow_mut() = signature;
    panel.flexible_cells.borrow_mut().clear();
    clear(&panel.table_header);
    clear(&panel.list);
    let adjustment = panel.scroller.vadjustment();
    if rows.len() > panel.keys.borrow().len() && adjustment.upper() > adjustment.page_size() {
        app.await_agent_chats_layout(panel);
    }
    *panel.keys.borrow_mut() = rows.iter().map(LocalSessionRow::key).collect();
    header(app, panel, &layout, &rows);
    let data = TableData {
        rows: &rows,
        layout: &layout,
        selection: &selection,
        panel,
    };
    let grouped = if grouping == 5 {
        render_threads(app, &data, groups, &topics)
    } else {
        HashSet::new()
    };
    render_flat(app, &data, grouping, &grouped);
    if rows.is_empty() {
        panel.list.append(&empty_state(app));
    }
}
struct TableData<'a> {
    rows: &'a [LocalSessionRow],
    layout: &'a SessionColumnLayout,
    selection: &'a std::collections::BTreeSet<String>,
    panel: &'a AgentChatsPanel,
}
fn render_threads(
    app: &App,
    data: &TableData<'_>,
    source: TopicsSource,
    _projects: &[crate::models::WorkTopic],
) -> HashSet<String> {
    let mut grouped = HashSet::new();
    match source {
        TopicsSource::WorkGroups(mut groups) if !groups.is_empty() => {
            data.panel.list.append(&text(
                crate::models::TOPICS_FROM_PIPELINE,
                &["caption", "secondary"],
            ));
            let search = app.with_state(|state| state.session_search.clone());
            groups.retain(|group| {
                search.is_empty()
                    || group.matches(&search)
                    || data.rows.iter().any(|row| {
                        group.outline().iter().any(|(_, node)| {
                            node.session.source == row.source()
                                && node.session.session_id == row.session_id()
                        })
                    })
            });
            if groups.is_empty() {
                let words = if search.is_empty() {
                    crate::models::TOPICS_FROM_PIPELINE_EMPTY
                } else {
                    crate::models::TOPICS_NO_MATCH
                };
                data.panel
                    .list
                    .append(&text(words, &["caption", "secondary"]));
            }
            for group in groups {
                render_pipeline_group(app, data, &group, &mut grouped);
            }
        }
        _ => {
            // Centred with room around it, as on the Mac.
            let note = text(
                "Task grouping is not available yet. Your sessions are listed below.",
                &["caption", "secondary"],
            );
            note.set_halign(gtk::Align::Center);
            note.set_margin_top(16);
            note.set_margin_bottom(16);
            data.panel.list.append(&note);
        }
    }
    if !grouped.is_empty() && grouped.len() < data.rows.len() {
        data.panel.list.append(&group_header(
            "Other sessions",
            "",
            data.rows.len() - grouped.len(),
        ));
    }
    grouped
}

fn render_pipeline_group(
    app: &App,
    data: &TableData<'_>,
    group: &crate::models::WorkGroupTopic,
    grouped: &mut HashSet<String>,
) {
    let TableData {
        rows,
        layout,
        selection,
        panel,
    } = *data;
    if group
        .expires_at
        .is_some_and(|expires| chrono::Utc::now() >= expires)
    {
        return;
    }
    let members: Vec<_> = rows
        .iter()
        .filter(|row| {
            group.outline().iter().any(|(_, node)| {
                node.session.source == row.source() && node.session.session_id == row.session_id()
            })
        })
        .collect();
    if members.is_empty()
        && !app.with_state(|state| {
            state.session_search.is_empty() || group.matches(&state.session_search)
        })
    {
        return;
    }
    let now = chrono::Utc::now();
    let present: Vec<_> = group
        .outline()
        .iter()
        .map(|(_, node)| node.is_present(now))
        .collect();
    let header = collapsible(
        app,
        &group.id,
        &crate::ui::work_group_topics::work_group_header(&group, &present),
    );
    header.set_widget_name(&format!("work-group {}", group.id));
    panel.list.append(&header);
    if !group.generated_summary.is_empty() {
        let summary = text(&group.generated_summary, &["caption", "secondary"]).wrapped();
        crate::ui::zoom::margins(&summary, 0, 48, 12, 18);
        panel.list.append(&summary);
    }
    let open = !panel.collapsed.borrow().contains(&group.id);
    for row in &members {
        grouped.insert(row.key());
    }
    if !open {
        return;
    }
    for (depth, node) in group.outline() {
        if let Some(row) = members.iter().find(|row| {
            row.source() == node.session.source && row.session_id() == node.session.session_id
        }) {
            append_thread_row(app, data, row, depth);
        } else {
            render_remote(app, data, group, node, depth);
        }
    }
}
fn render_remote(
    app: &App,
    data: &TableData<'_>,
    group: &crate::models::WorkGroupTopic,
    node: &crate::models::WorkGroupNode,
    depth: usize,
) {
    let key = format!("{}:{}", node.session.source, node.session.session_id);
    if app.session_hidden(&key)
        || app.local_session_rows().iter().any(|row| {
            row.source() == node.session.source && row.session_id() == node.session.session_id
        })
    {
        return;
    }
    let button = crate::ui::work_group_topics::work_group_session(
        app,
        &group.id,
        node,
        depth,
        node.is_present(chrono::Utc::now()),
        true,
    );
    crate::ui::zoom::margins(&button, 0, 18, 0, 50);
    button.add_css_class("session-table-remote");
    if let Some(content) = button.child().and_downcast::<gtk::Box>() {
        if let Some(badge) = content.first_child() {
            content.remove(&badge);
        }
        content.prepend(&appearance::badge(&node.session.source));
    }
    data.panel.list.append(&button);
}

fn render_flat(app: &App, data: &TableData<'_>, grouping: u32, grouped: &HashSet<String>) {
    let shown: Vec<_> = data
        .rows
        .iter()
        .filter(|row| !grouped.contains(&row.key()))
        .collect();
    if grouping == 0 || grouping == 5 {
        for row in shown {
            append_row(app, data, row);
        }
        return;
    }
    let mut groups: Vec<(String, Vec<&LocalSessionRow>)> = Vec::new();
    for row in shown {
        let key = group_key(app, grouping, row);
        if let Some((_, members)) = groups.iter_mut().find(|(title, _)| title == &key) {
            members.push(row);
        } else {
            groups.push((key, vec![row]));
        }
    }
    for (key, members) in groups {
        let id = format!("{grouping}:{key}");
        data.panel.list.append(&collapsible(
            app,
            &id,
            &group_header(&key, "", members.len()),
        ));
        if data.panel.collapsed.borrow().contains(&id) {
            continue;
        }
        for row in members {
            append_row(app, data, row);
        }
    }
}
fn group_key(app: &App, grouping: u32, row: &LocalSessionRow) -> String {
    match grouping {
        1 => row.source().to_string(),
        2 => {
            let project = row.project();
            if project.is_empty() {
                "No project".into()
            } else {
                project
            }
        }
        3 => activity(app, row),
        4 => crate::models::local_session_week(row.updated()),
        _ => "This computer".into(),
    }
}

fn header(
    app: &App,
    panel: &AgentChatsPanel,
    layout: &SessionColumnLayout,
    rows: &[LocalSessionRow],
) {
    let select = gtk::CheckButton::new();
    widgets::name(&select, "Select all");
    let keys: Vec<_> = rows.iter().map(LocalSessionRow::key).collect();
    select.set_active(
        !keys.is_empty()
            && app.with_state(|state| keys.iter().all(|key| state.session_selection.contains(key))),
    );
    let weak = app.downgrade();
    select.connect_toggled(move |check| {
        if let Some(app) = weak.upgrade() {
            app.update_state(|state| {
                state.session_selection = if check.is_active() {
                    keys.iter().cloned().collect()
                } else {
                    Default::default()
                };
            });
            app.render_agent_chats();
        }
    });
    panel.table_header.append(&select);
    for column in layout.visible() {
        let button = column_header(app, panel, layout, column);
        panel
            .table_header
            .append(&column_widget(panel, &button, layout, column, 32));
    }
}

fn column_header(
    app: &App,
    panel: &AgentChatsPanel,
    layout: &SessionColumnLayout,
    column: SessionColumn,
) -> gtk::Button {
    let sort = app
        .shell()
        .map(|s| s.pages.sessions.sort.get())
        .unwrap_or_default();
    let active = column.sort_column() == Some(sort.column);
    let label = if column == SessionColumn::Upload && layout.hides_upload_label() {
        String::new()
    } else if column == SessionColumn::Session {
        format!("Session  {}", panel.pager.total())
    } else if active {
        format!(
            "{} {}",
            column.title(),
            if sort.ascending { "↑" } else { "↓" }
        )
    } else {
        column.title().into()
    };
    let button = gtk::Button::with_label(&label);
    widgets::name(&button, column.title());
    button.add_css_class("flat");
    if active {
        button.add_css_class("sort-active");
    }
    button.set_hexpand(Some(column) == layout.expanding_column());
    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
        label.set_xalign(0.0);
    }
    crate::ui::zoom::size(&button, layout.width(column), 32);
    button.set_sensitive(column.sort_column().is_some());
    if column.sort_column().is_none() {
        button.set_tooltip_text(Some("Machine sorting is not available for local sessions."));
    }
    let weak = app.downgrade();
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            if let (Some(shell), Some(sort)) = (app.shell(), column.sort_column()) {
                let mut order = shell.pages.sessions.sort.get();
                order.select(sort);
                shell.pages.sessions.sort.set(order);
                app.session_query_changed();
                app.refresh_uploader(true);
                app.render_agent_chats();
            }
        }
    });
    button
}

fn collapsible(app: &App, id: &str, content: &impl IsA<gtk::Widget>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.set_child(Some(content));
    let (app, id) = (app.clone(), id.to_string());
    button.connect_clicked(move |_| {
        if let Some(shell) = app.shell() {
            let mut collapsed = shell.agent_chats.collapsed.borrow_mut();
            if !collapsed.remove(&id) {
                collapsed.insert(id.clone());
            }
            drop(collapsed);
            app.render_agent_chats();
        }
    });
    button
}

fn group_header(title: &str, summary: &str, count: usize) -> gtk::Box {
    let root = vbox(5, &["topic-row"]);
    widgets::pad(&root, 14, Some(24), None);
    let heading = hbox(8, &[]);
    heading.append(&text(title, &["row-title"]));
    if count > 0 {
        heading.append(&text(&count.to_string(), &["caption", "secondary"]));
    }
    root.append(&heading);
    if !summary.is_empty() {
        root.append(&text(summary, &["caption", "secondary"]).wrapped());
    }
    root
}

fn activity(app: &App, row: &LocalSessionRow) -> String {
    app.with_state(|state| {
        SessionActivityIndex::new(&state.archived_agents, &state.roster)
            .with_archive_snapshot(state.session_query.archived_keys.as_ref())
            .activity(row)
            .to_string()
    })
}

/// A long machine name must not move its cells away from the header grid.
fn column_widget(
    panel: &AgentChatsPanel,
    widget: &impl IsA<gtk::Widget>,
    layout: &SessionColumnLayout,
    column: SessionColumn,
    height: i32,
) -> gtk::Widget {
    if Some(column) == layout.expanding_column() {
        panel
            .flexible_cells
            .borrow_mut()
            .push(widget.as_ref().clone());
        return widget.as_ref().clone();
    }
    let fixed = widgets::Sized::new(
        crate::ui::zoom::px(layout.width(column)),
        crate::ui::zoom::px(height),
        widget,
    );
    fixed.set_overflow(gtk::Overflow::Hidden);
    fixed.upcast()
}

/// Resize retained controls without rebuilding row contents or signal handlers.
fn resize_flexible_cells(panel: &AgentChatsPanel, layout: &SessionColumnLayout) {
    if let Some(column) = layout.expanding_column() {
        for widget in panel.flexible_cells.borrow().iter() {
            // The normal zoom redraw rebuilds registered base sizes. Do not
            // append a new zoom-registry entry for every live-resize pixel.
            widget.set_width_request(crate::ui::zoom::px(layout.width(column)));
        }
    }
}

/// Sessions' empty table, as the Mac's `SessionsEmptyState`: none yet, or
/// nothing matching with a way to clear the search.
fn empty_state(app: &App) -> gtk::Box {
    use crate::models::{
        SESSIONS_CLEAR_SEARCH, SESSIONS_EMPTY, SESSIONS_EMPTY_DETAIL, SESSIONS_NO_MATCHES,
    };
    let root = vbox(8, &["sessions-empty"]);
    root.set_halign(gtk::Align::Center);
    crate::ui::zoom::margins(&root, 48, 0, 48, 0);
    let searching = !app.with_state(|state| state.session_search.trim().is_empty());
    if searching {
        root.append(&widgets::icon("system-search-symbolic", 20));
        root.append(&text(SESSIONS_NO_MATCHES, &["placeholder-title"]).centered());
        let clear = widgets::button(
            SESSIONS_CLEAR_SEARCH,
            &[],
            app.on(|app| app.set_session_search("")),
        );
        clear.set_halign(gtk::Align::Center);
        root.append(&clear);
    } else {
        root.append(&text(SESSIONS_EMPTY, &["placeholder-title"]).centered());
        let detail = text(SESSIONS_EMPTY_DETAIL, &["secondary"]).wrapped().centered();
        detail.set_max_width_chars(48);
        root.append(&detail);
    }
    root
}
