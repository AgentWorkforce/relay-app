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

/// The bulk bar (spec Part A §3.8): `N selected`, `Select all N`, Messages
/// and Upload switches for every selected session (a mixed selection shows
/// them off), Hide or Unhide, and a close button that clears the selection.
pub(in crate::ui::agent_chats) fn render_bulk(
    app: &App,
    panel: &AgentChatsPanel,
    all_rows: &[LocalSessionRow],
    selection: &std::collections::BTreeSet<String>,
) {
    let chosen: Vec<&LocalSessionRow> = all_rows
        .iter()
        .filter(|row| selection.contains(&row.key()))
        .collect();
    let keys: Vec<String> = chosen.iter().map(|row| row.key()).collect();
    let (messages_on, toggleable) = app.with_state(|state| {
        let on = !chosen.is_empty()
            && chosen.iter().all(|row| {
                row.relay
                    .as_ref()
                    .is_some_and(|session| state.presence_of(session).is_on())
            });
        let toggleable: Vec<agent_relay_node::relay::contract::agents::LocalSession> = chosen
            .iter()
            .filter_map(|row| row.relay.as_ref())
            .filter(|session| state.can_toggle(session, state.presence_of(session)))
            .cloned()
            .collect();
        (on, toggleable)
    });
    let toggleable: Vec<agent_relay_node::relay::contract::agents::LocalSession> = toggleable
        .into_iter()
        .filter(|session| {
            !app.session_hidden(&session.upload_key().unwrap_or_else(|| session.target.key()))
        })
        .collect();
    let upload_on = !chosen.is_empty()
        && chosen
            .iter()
            .all(|row| row.upload.as_ref().is_some_and(|upload| upload.included));
    let uploaded: Vec<String> = chosen
        .iter()
        .filter(|row| row.upload.as_ref().is_some_and(|upload| upload.included))
        .map(|row| row.key())
        .collect();
    let all_hidden = !chosen.is_empty() && keys.iter().all(|key| app.session_hidden(key));
    let can_delete = app.with_state(|state| state.can_delete_from_cloud());
    let signature = format!(
        "{keys:?}|{}|{messages_on}|{}|{upload_on}|{all_hidden}|{can_delete}",
        all_rows.len(),
        toggleable.len()
    );
    if *panel.bulk_drawn.borrow() == signature {
        return;
    }
    *panel.bulk_drawn.borrow_mut() = signature;
    clear(&panel.bulk);
    panel.bulk.set_visible(!chosen.is_empty());
    if chosen.is_empty() {
        return;
    }
    let bar = hbox(16, &["sessions-bulk-bar"]);
    bar.append(&text(&format!("{} selected", chosen.len()), &[]));
    if chosen.len() < all_rows.len() {
        let every: Vec<String> = all_rows.iter().map(LocalSessionRow::key).collect();
        let app = app.clone();
        bar.append(&widgets::button(
            &format!("Select all {}", all_rows.len()),
            &["flat", "link"],
            move || {
                app.update_state(|state| state.session_selection = every.iter().cloned().collect());
                app.render_agent_chats();
            },
        ));
    }
    let separator = gtk::Separator::new(gtk::Orientation::Vertical);
    separator.add_css_class("sessions-bulk-separator");
    bar.append(&separator);
    let messages = hbox(8, &[]);
    messages.append(&text("Messages", &[]));
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.set_active(messages_on);
    switch.set_sensitive(!toggleable.is_empty());
    widgets::name(&switch, "Messages");
    switch.set_widget_name("sessions-bulk-messages");
    {
        let app = app.clone();
        switch.connect_state_set(move |_, on| {
            for session in &toggleable {
                app.toggle_relay(session, on);
            }
            gtk::glib::Propagation::Stop
        });
    }
    messages.append(&switch);
    bar.append(&messages);
    let upload = hbox(8, &[]);
    upload.append(&text("Upload", &[]));
    let switch = gtk::Switch::new();
    switch.set_valign(gtk::Align::Center);
    switch.set_active(upload_on);
    switch.set_sensitive(!upload_on || can_delete);
    widgets::name(&switch, "Upload");
    switch.set_widget_name("sessions-bulk-upload");
    {
        let (app, keys) = (app.clone(), keys.clone());
        switch.connect_state_set(move |_, on| {
            if on {
                app.request_upload_change(keys.clone(), true);
            } else if !uploaded.is_empty() {
                app.request_upload_change(uploaded.clone(), false);
            }
            gtk::glib::Propagation::Stop
        });
    }
    upload.append(&switch);
    bar.append(&upload);
    {
        let (app, keys) = (app.clone(), keys.clone());
        bar.append(&widgets::button(
            if all_hidden { "Unhide" } else { "Hide" },
            &["flat"],
            move || {
                if !all_hidden {
                    app.update_state(|state| state.session_selection.clear());
                }
                app.set_sessions_hidden(keys.clone(), !all_hidden);
            },
        ));
    }
    let close = {
        let app = app.clone();
        widgets::button("×", &["flat", "sessions-bulk-close"], move || {
            app.update_state(|state| state.session_selection.clear());
            app.render_agent_chats();
        })
    };
    close.set_tooltip_text(Some("Clear selection"));
    widgets::name(&close, "Clear selection");
    close.set_widget_name("sessions-bulk-close");
    bar.append(&close);
    panel.bulk.append(&bar);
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
