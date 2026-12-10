//! Session cells, selection and bulk actions.
use super::*;

fn table_row(
    app: &App,
    row: &LocalSessionRow,
    layout: &SessionColumnLayout,
    selection: &std::collections::BTreeSet<String>,
    depth: usize,
    panel: &AgentChatsPanel,
) -> gtk::Box {
    let root = hbox(12, &["session-table-row"]);
    if selection.contains(&row.key()) {
        root.add_css_class("selected");
    }
    let select = gtk::CheckButton::new();
    select.set_active(selection.contains(&row.key()));
    widgets::name(&select, &format!("Select {}", row.title()));
    let (weak, key) = (app.downgrade(), row.key());
    select.connect_toggled(move |choice| {
        if let Some(app) = weak.upgrade() {
            app.update_state(|state| {
                if choice.is_active() {
                    state.session_selection.insert(key.clone());
                } else {
                    state.session_selection.remove(&key);
                }
            });
            app.render_agent_chats();
        }
    });
    root.append(&select);
    for column in layout.visible() {
        let holder = hbox(4, &[]);
        crate::ui::zoom::size(&holder, layout.width(column), 56);
        holder.set_hexpand(Some(column) == layout.expanding_column());
        match column {
            SessionColumn::Session => {
                appearance::session(app, row, &holder, depth);
                append_unhide(app, row, &holder);
            }
            SessionColumn::Relay => {
                if let Some(session) = &row.relay {
                    let (on, enabled, help) = app.with_state(|state| {
                        let presence = state.presence_of(session);
                        (
                            presence.is_on(),
                            state.can_toggle(session, presence),
                            state.switch_help(session, presence),
                        )
                    });
                    let switch = gtk::Switch::new();
                    switch.set_halign(gtk::Align::Start);
                    switch.set_valign(gtk::Align::Center);
                    switch.set_active(on);
                    switch.set_sensitive(enabled && !app.session_hidden(&row.key()));
                    switch.set_tooltip_text(Some(help));
                    widgets::name(&switch, &format!("Messages for {}", row.title()));
                    let (app, session) = (app.clone(), session.clone());
                    switch.connect_state_set(move |_, on| {
                        app.toggle_relay(&session, on);
                        gtk::glib::Propagation::Stop
                    });
                    holder.append(&switch);
                } else {
                    let switch = gtk::Switch::new();
                    switch.set_halign(gtk::Align::Start);
                    switch.set_valign(gtk::Align::Center);
                    switch.set_sensitive(false);
                    switch.set_tooltip_text(Some("Messages are not available for this session."));
                    widgets::name(&switch, &format!("Messages for {}", row.title()));
                    holder.append(&switch);
                }
            }
            SessionColumn::Status => holder.append(&appearance::status(&activity(app, row))),
            SessionColumn::Upload => {
                holder.append(&appearance::upload(app, row, layout.hides_upload_label()))
            }
            _ => {
                let value = match column {
                    SessionColumn::Machine => gtk::glib::host_name().to_string(),
                    SessionColumn::Status => activity(app, row),
                    SessionColumn::Project => row.project(),
                    SessionColumn::Updated => topic_age(
                        row.updated()
                            .and_then(chrono::DateTime::from_timestamp_millis),
                        chrono::Utc::now(),
                    ),
                    SessionColumn::Created => row.created(),
                    SessionColumn::Harness => row.source().to_string(),
                    SessionColumn::Model => row.model_name(),
                    SessionColumn::Reasoning => row.reasoning().to_string(),
                    SessionColumn::Directory => row.directory(),
                    SessionColumn::SessionID => row.session_id(),
                    SessionColumn::Upload => app.with_state(|state| {
                        row.upload
                            .as_ref()
                            .map(|upload| {
                                SessionUploadState::of(upload, state.status.as_ref())
                                    .title()
                                    .to_string()
                            })
                            .unwrap_or_else(|| "Indexing".into())
                    }),
                    _ => String::new(),
                };
                holder.append(&text(&value, &[]).ellipsized());
            }
        }
        root.append(&column_widget(panel, &holder, layout, column, 56));
    }
    root
}

pub(super) fn bulk(app: &App, keys: Vec<String>) -> gtk::Box {
    let bar = hbox(12, &[]);
    bar.append(&text(&format!("{} selected", keys.len()), &[]));
    for (label, action) in [
        ("Upload", 0),
        ("Hide", 1),
        ("Delete cloud copies", 2),
        ("Clear", 3),
    ] {
        let (app, keys) = (app.clone(), keys.clone());
        bar.append(&widgets::button(label, &["flat"], move || match action {
            0 => app.request_upload_change(keys.clone(), true),
            1 => app.set_sessions_hidden(keys.clone(), true),
            2 => app.request_upload_change(keys.clone(), false),
            _ => {
                app.update_state(|state| state.session_selection.clear());
                app.render_agent_chats();
            }
        }));
    }
    bar
}

fn append_unhide(app: &App, row: &LocalSessionRow, holder: &gtk::Box) {
    if !app.session_hidden(&row.key()) {
        return;
    }
    let (app, key) = (app.clone(), row.key());
    holder.append(&widgets::button("Unhide", &["flat"], move || {
        app.set_sessions_hidden(vec![key.clone()], false)
    }));
}

pub(super) fn append_row(app: &App, data: &TableData<'_>, row: &LocalSessionRow) {
    append_thread_row(app, data, row, 0);
}

pub(super) fn append_thread_row(
    app: &App,
    data: &TableData<'_>,
    row: &LocalSessionRow,
    depth: usize,
) {
    let widget = table_row(app, row, data.layout, data.selection, depth, data.panel);
    if data
        .rows
        .iter()
        .position(|candidate| candidate.key() == row.key())
        .unwrap_or(0)
        % 2
        == 1
    {
        widget.add_css_class("stripe");
    }
    data.panel.list.append(&widget);
}
