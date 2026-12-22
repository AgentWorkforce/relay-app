//! The table's header: Select all and the column titles that sort.
use super::*;

pub(super) fn header(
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
