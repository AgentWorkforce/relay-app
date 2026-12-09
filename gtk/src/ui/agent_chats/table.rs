//! Sessions table and Display, matching LocalSessionsView.swift.
use super::*;
use crate::models::{SessionColumn, SessionColumnLayout, SessionActivityIndex, SessionUploadState, SESSION_COLUMNS_KEY};

const GROUPS: [&str; 7] = ["No grouping", "Agent tool", "Project", "Status", "Week", "By thread", "Machine"];

pub(super) fn connect(app: &App, panel: &AgentChatsPanel) {
    let ask = gtk::Entry::new();
    ask.set_hexpand(true);
    ask.set_placeholder_text(Some("Ask the Orchestrator about these sessions…"));
    let send = std::rc::Rc::new(app.on({
        let ask = ask.clone();
        move |app| {
            if ask.text().trim().is_empty() { return; }
            let filter = app.with_state(|state| state.session_search.clone());
            let draft = format!("[Sessions filter: {}]\n{}", if filter.is_empty() { "All sessions" } else { &filter }, ask.text());
            app.go(crate::ui::state::Page::Home);
            app.compose_skip_message(&draft);
            ask.set_text("");
        }
    }));
    let action = send.clone();
    ask.connect_activate(move |_| action());
    panel.toolbar.append(&ask);
    panel.toolbar.append(&widgets::button("Ask", &["flat"], move || send()));
    let display = gtk::MenuButton::new();
    display.set_label("Display");
    display.add_css_class("flat");
    let pop = gtk::Popover::new();
    display.set_popover(Some(&pop));
    let weak = app.downgrade();
    pop.connect_show(move |pop| { if let Some(app) = weak.upgrade() { display_options(&app, pop); } });
    panel.toolbar.append(&display);
}

fn display_options(app: &App, pop: &gtk::Popover) {
    let root = vbox(12, &[]);
    widgets::pad(&root, 16, None, None);
    crate::ui::zoom::size(&root, 300, -1);
    let row = hbox(12, &[]);
    let title = text("Grouping", &[]); title.set_hexpand(true); row.append(&title);
    let grouping = gtk::DropDown::from_strings(&GROUPS);
    grouping.set_selected(app.shell().map(|s| s.pages.sessions.grouping.get()).unwrap_or(5));
    let weak = app.downgrade();
    grouping.connect_selected_notify(move |choice| {
        if let Some(app) = weak.upgrade() {
            if let Some(shell) = app.shell() { shell.pages.sessions.grouping.set(choice.selected()); }
            app.refresh_topic_sources(); app.render_agent_chats(); app.refresh_saved_view_indicator();
        }
    });
    row.append(&grouping); root.append(&row);
    let hidden = gtk::CheckButton::with_label("Show hidden sessions"); hidden.set_active(app.show_hidden_sessions());
    let weak = app.downgrade(); hidden.connect_toggled(move |choice| { if let Some(app) = weak.upgrade() { app.set_show_hidden_sessions(choice.is_active()); } });
    root.append(&hidden); root.append(&gtk::Separator::new(gtk::Orientation::Horizontal)); root.append(&text("Columns", &["secondary"]));
    let layout = app.session_columns();
    for column in SessionColumn::ALL.into_iter().filter(|column| ![SessionColumn::Session, SessionColumn::Status, SessionColumn::Updated, SessionColumn::Relay, SessionColumn::Upload].contains(column)) {
        let choice = gtk::CheckButton::with_label(column.title()); choice.set_active(layout.visible().contains(&column));
        let weak = app.downgrade();
        choice.connect_toggled(move |choice| {
            if let Some(app) = weak.upgrade() {
                let mut layout = app.session_columns(); layout.set_visible(column, choice.is_active());
                let _ = app.inner.prefs.borrow_mut().set(SESSION_COLUMNS_KEY, layout.value());
                app.render_agent_chats(); app.refresh_saved_view_indicator();
            }
        }); root.append(&choice);
    }
    root.append(&widgets::button("Reset display", &["flat"], {
        let (app, pop) = (app.clone(), pop.clone());
        move || {
            let _ = app.inner.prefs.borrow_mut().set(SESSION_COLUMNS_KEY, SessionColumnLayout::default().value());
            if let Some(shell) = app.shell() { shell.pages.sessions.grouping.set(5); }
            app.render_agent_chats(); display_options(&app, &pop);
        }
    }));
    pop.set_child(Some(&root));
}

pub(super) fn render(app: &App, panel: &AgentChatsPanel) {
    let mut rows = app.session_rows();
    panel.available.set(rows.len());
    rows.truncate(panel.drawn_limit.get());
    let grouping = app.shell().map(|s| s.pages.sessions.grouping.get()).unwrap_or(5);
    let layout = app.session_columns();
    let selection = app.with_state(|state| state.session_selection.clone());
    let groups = app.topics_source();
    let topics = app.with_state(|state| state.workspace.topics());
    let now = chrono::Utc::now();
    let statuses: Vec<_> = rows.iter().map(|row| activity(app, row)).collect();
    let signature = format!("table|{:?}|{:?}|{}|{grouping}|{:?}|{selection:?}|{groups:?}|{topics:?}|{}", panel.collapsed.borrow(), statuses, now.timestamp() / 60, layout, serde_json::to_string(&rows).unwrap_or_default());
    if *panel.drawn.borrow() == signature { return; }
    *panel.drawn.borrow_mut() = signature;
    clear(&panel.table_header); clear(&panel.list);
    let adjustment = panel.scroller.vadjustment();
    if rows.len() > panel.keys.borrow().len() && adjustment.upper() > adjustment.page_size() { app.await_agent_chats_layout(panel); }
    *panel.keys.borrow_mut() = rows.iter().map(LocalSessionRow::key).collect();
    header(app, panel, &layout, &rows);
    if !selection.is_empty() { panel.list.append(&bulk(app, selection.iter().cloned().collect())); }
    let mut grouped = HashSet::new();
    if grouping == 5 {
        if let TopicsSource::WorkGroups(groups) = groups {
            for group in groups {
                let members: Vec<_> = rows.iter().filter(|row| group.outline().iter().any(|(_, node)| node.session.source == row.source() && node.session.session_id == row.session_id())).collect();
                if members.is_empty() { continue; }
                let present: Vec<_> = group.outline().iter().map(|(_, node)| node.is_present(now)).collect();
                panel.list.append(&crate::ui::work_group_topics::work_group_header(&group, &present));
                for row in members { grouped.insert(row.key()); panel.list.append(&table_row(app, row, &layout, &selection)); }
            }
        } else {
            for topic in topics {
                let members: Vec<_> = rows.iter().filter(|row| topic.sessions.iter().any(|session| session.source == row.source() && session.session_id == row.session_id())).collect();
                if members.is_empty() { continue; }
                panel.list.append(&group_header(&topic.name, &topic.summary, members.len()));
                for row in members { grouped.insert(row.key()); panel.list.append(&table_row(app, row, &layout, &selection)); }
            }
        }
        if grouped.is_empty() { panel.list.append(&text("Task grouping is not available yet. Your sessions are listed below.", &["caption", "secondary"])); }
        else if grouped.len() < rows.len() { panel.list.append(&group_header("Other sessions", "", rows.len() - grouped.len())); }
    }
    let mut last = String::new();
    for row in rows.iter().filter(|row| !grouped.contains(&row.key())).take(panel.drawn_limit.get()) {
        if grouping != 0 && grouping != 5 {
            let key = match grouping {
                1 => row.source().to_string(), 2 => row.project(), 3 => activity(app, row),
                4 => row.updated().and_then(chrono::DateTime::from_timestamp_millis).map(|date| date.format("Week of %G-W%V").to_string()).unwrap_or_else(|| "Unknown week".into()),
                _ => "This computer".into(),
            };
            if key != last { panel.list.append(&group_header(&key, "", 0)); last = key; }
        }
        panel.list.append(&table_row(app, row, &layout, &selection));
    }
    if rows.is_empty() { panel.list.append(&text("No sessions match these filters.", &["secondary"])); }
}

fn header(app: &App, panel: &AgentChatsPanel, layout: &SessionColumnLayout, rows: &[LocalSessionRow]) {
    let select = gtk::CheckButton::new(); widgets::name(&select, "Select all");
    let keys: Vec<_> = rows.iter().map(LocalSessionRow::key).collect();
    select.set_active(!keys.is_empty() && app.with_state(|state| keys.iter().all(|key| state.session_selection.contains(key))));
    let weak = app.downgrade(); select.connect_toggled(move |check| {
        if let Some(app) = weak.upgrade() {
            app.update_state(|state| { state.session_selection = if check.is_active() { keys.iter().cloned().collect() } else { Default::default() }; }); app.render_agent_chats();
        }
    });
    panel.table_header.append(&select);
    for column in layout.visible() {
        let button = gtk::Button::with_label(column.title()); button.add_css_class("flat");
        crate::ui::zoom::size(&button, layout.width(column), 36);
        let weak = app.downgrade(); button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() { if let (Some(shell), Some(sort)) = (app.shell(), column.sort_column()) {
                let mut order = shell.pages.sessions.sort.get(); order.select(sort); shell.pages.sessions.sort.set(order);
                app.session_query_changed(); app.refresh_uploader(true); app.render_agent_chats();
            } }
        }); panel.table_header.append(&button);
    }
}

fn group_header(title: &str, summary: &str, count: usize) -> gtk::Box {
    let root = vbox(5, &["topic-row"]); widgets::pad(&root, 14, Some(24), None);
    root.append(&text(&format!("{title}{}", if count > 0 { format!("  {count}") } else { String::new() }), &["row-title"]));
    if !summary.is_empty() { root.append(&text(summary, &["caption", "secondary"]).wrapped()); }
    root
}

fn activity(app: &App, row: &LocalSessionRow) -> String {
    app.with_state(|state| SessionActivityIndex::new(&state.archived_agents, &state.roster).with_archive_snapshot(state.session_query.archived_keys.as_ref()).activity(row).to_string())
}

fn table_row(app: &App, row: &LocalSessionRow, layout: &SessionColumnLayout, selection: &std::collections::BTreeSet<String>) -> gtk::Box {
    let root = hbox(16, &["session-table-row"]); widgets::pad(&root, 8, Some(24), None);
    let select = gtk::CheckButton::new(); select.set_active(selection.contains(&row.key())); widgets::name(&select, &format!("Select {}", row.title()));
    let (weak, key) = (app.downgrade(), row.key()); select.connect_toggled(move |choice| {
        if let Some(app) = weak.upgrade() { app.update_state(|state| { if choice.is_active() { state.session_selection.insert(key.clone()); } else { state.session_selection.remove(&key); } }); app.render_agent_chats(); }
    }); root.append(&select);
    for column in layout.visible() {
        let holder = hbox(4, &[]); crate::ui::zoom::size(&holder, layout.width(column), 44);
        match column {
            SessionColumn::Session => {
                let open = gtk::Button::new(); open.add_css_class("flat");
                let line = hbox(10, &[]); line.append(&widgets::agent_badge(&row.icon_source(), 22));
                let words = vbox(3, &[]); words.append(&text(&row.title(), &["row-title"]).ellipsized()); words.append(&text(&row.project(), &["caption", "secondary"]).ellipsized()); line.append(&words); open.set_child(Some(&line));
                let (app, row) = (app.clone(), row.clone()); open.connect_clicked(move |_| app.open_session_conversation(&row)); holder.append(&open);
            }
            SessionColumn::Relay => {
                if let Some(session) = &row.relay {
                    let (on, enabled, help) = app.with_state(|state| { let presence = state.presence_of(session); (presence.is_on(), state.can_toggle(session, presence), state.switch_help(session, presence)) });
                    let switch = gtk::Switch::new(); switch.set_active(on); switch.set_sensitive(enabled && !app.session_hidden(&row.key())); switch.set_tooltip_text(Some(help)); widgets::name(&switch, &format!("Messages for {}", row.title()));
                    let (app, session) = (app.clone(), session.clone()); switch.connect_state_set(move |_, on| { app.toggle_relay(&session, on); gtk::glib::Propagation::Stop }); holder.append(&switch);
                } else { holder.append(&text("Unavailable", &["secondary"])); }
            }
            _ => {
                let value = match column {
                    SessionColumn::Machine => gtk::glib::host_name().to_string(), SessionColumn::Status => activity(app, row), SessionColumn::Project => row.project(),
                    SessionColumn::Updated => topic_age(row.updated().and_then(chrono::DateTime::from_timestamp_millis), chrono::Utc::now()),
                    SessionColumn::Created => row.created(), SessionColumn::Harness => row.source().to_string(), SessionColumn::Model => row.model_name(),
                    SessionColumn::Reasoning => row.reasoning().to_string(), SessionColumn::Directory => row.directory(), SessionColumn::SessionID => row.session_id(),
                    SessionColumn::Upload => app.with_state(|state| row.upload.as_ref().map(|upload| SessionUploadState::of(upload, state.status.as_ref()).title().to_string()).unwrap_or_else(|| "Indexing".into())),
                    _ => String::new(),
                }; holder.append(&text(&value, &[]).ellipsized());
            }
        }
        root.append(&holder);
    }
    root
}

fn bulk(app: &App, keys: Vec<String>) -> gtk::Box {
    let bar = hbox(12, &[]); bar.append(&text(&format!("{} selected", keys.len()), &[]));
    for (label, action) in [("Upload", 0), ("Hide", 1), ("Delete cloud copies", 2), ("Clear", 3)] {
        let (app, keys) = (app.clone(), keys.clone());
        bar.append(&widgets::button(label, &["flat"], move || {
            match action {
                0 => app.request_upload_change(keys.clone(), true), 1 => app.set_sessions_hidden(keys.clone(), true),
                2 => app.request_upload_change(keys.clone(), false), _ => { app.update_state(|state| state.session_selection.clear()); app.render_agent_chats(); }
            }
        }));
    }
    bar
}
