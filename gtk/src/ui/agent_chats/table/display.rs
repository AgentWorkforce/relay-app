//! The sessions Ask field and Display popover.
use super::*;

const GROUPS: [&str; 7] = [
    "No grouping",
    "Agent tool",
    "Project",
    "Status",
    "Week",
    "By thread",
    "Machine",
];

pub(in crate::ui::agent_chats) fn connect(app: &App, panel: &AgentChatsPanel) {
    let ask = gtk::Entry::new();
    ask.set_hexpand(true);
    ask.set_placeholder_text(Some("Ask Skip about these sessions…"));
    let send = std::rc::Rc::new(app.on({
        let ask = ask.clone();
        move |app| {
            if ask.text().trim().is_empty() || !app.skip_enabled() {
                return;
            }
            let filter = app.with_state(|state| state.session_search.clone());
            let title = if filter.is_empty() {
                "All sessions"
            } else {
                &filter
            };
            let scope = crate::models::OrchestratorScope {
                kind: "Sessions".into(),
                title: title.into(),
                reference: format!("[Sessions filter: {title}]"),
            };
            if let Some(shell) = app.shell() {
                {
                    let mut scopes = shell.skip.scopes.borrow_mut();
                    if !scopes.contains(&scope) {
                        scopes.push(scope);
                    }
                }
                shell
                    .skip
                    .entry
                    .set_text(&crate::models::skip_direct_restored(
                        &ask.text(),
                        &shell.skip.entry.text(),
                    ));
            }
            app.go(crate::ui::state::Page::Home);
            ask.set_text("");
        }
    }));
    let action = send.clone();
    ask.connect_activate(move |_| action());
    panel.toolbar.append(&ask);
    panel
        .toolbar
        .append(&widgets::button("Ask", &["flat"], move || send()));
    let display = gtk::MenuButton::new();
    display.set_label("Display");
    display.add_css_class("flat");
    let pop = gtk::Popover::new();
    display.set_popover(Some(&pop));
    let weak = app.downgrade();
    pop.connect_show(move |pop| {
        if let Some(app) = weak.upgrade() {
            display_options(&app, pop);
        }
    });
    panel.search_controls.append(&display);
}

fn display_options(app: &App, pop: &gtk::Popover) {
    let root = vbox(0, &["session-display-options"]);
    widgets::pad(&root, 6, Some(12), None);
    crate::ui::zoom::size(&root, 256, -1);
    let row = hbox(12, &[]);
    crate::ui::zoom::size(&row, -1, 36);
    let title = text("Grouping", &["secondary"]);
    title.set_hexpand(true);
    row.append(&title);
    let grouping = gtk::DropDown::from_strings(&GROUPS);
    grouping.set_selected(
        app.shell()
            .map(|s| s.pages.sessions.grouping.get())
            .unwrap_or(5),
    );
    let weak = app.downgrade();
    grouping.connect_selected_notify(move |choice| {
        if let Some(app) = weak.upgrade() {
            if let Some(shell) = app.shell() {
                shell.pages.sessions.grouping.set(choice.selected());
            }
            app.refresh_topic_sources();
            app.render_agent_chats();
            app.refresh_saved_view_indicator();
        }
    });
    row.append(&grouping);
    root.append(&row);
    let row = hbox(12, &[]);
    crate::ui::zoom::size(&row, -1, 36);
    let title = text("Show hidden sessions", &["secondary"]);
    title.set_hexpand(true);
    row.append(&title);
    let hidden = gtk::Switch::new();
    hidden.set_valign(gtk::Align::Center);
    widgets::name(&hidden, "Show hidden sessions");
    hidden.set_active(app.show_hidden_sessions());
    let weak = app.downgrade();
    hidden.connect_state_set(move |_, enabled| {
        if let Some(app) = weak.upgrade() {
            app.set_show_hidden_sessions(enabled);
        }
        gtk::glib::Propagation::Proceed
    });
    row.append(&hidden);
    root.append(&row);
    root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let columns = vbox(8, &[]);
    widgets::pad(&columns, 10, Some(0), Some(12));
    columns.append(&text("Columns", &["secondary"]));
    let chips = gtk::FlowBox::new();
    chips.set_selection_mode(gtk::SelectionMode::None);
    chips.set_homogeneous(false);
    chips.set_column_spacing(6);
    chips.set_row_spacing(6);
    chips.set_min_children_per_line(1);
    chips.set_max_children_per_line(3);
    let layout = app.session_columns();
    for column in [
        SessionColumn::Harness,
        SessionColumn::Model,
        SessionColumn::Directory,
        SessionColumn::Machine,
        SessionColumn::Created,
    ] {
        let choice = gtk::ToggleButton::with_label(column.title());
        choice.add_css_class("session-column-chip");
        choice.set_active(layout.visible().contains(&column));
        let weak = app.downgrade();
        choice.connect_toggled(move |choice| {
            if let Some(app) = weak.upgrade() {
                let mut layout = app.session_columns();
                layout.set_visible(column, choice.is_active());
                let _ = app
                    .inner
                    .prefs
                    .borrow_mut()
                    .set(SESSION_COLUMNS_KEY, layout.value());
                app.render_agent_chats();
                app.refresh_saved_view_indicator();
            }
        });
        chips.insert(&choice, -1);
    }
    columns.append(&chips);
    root.append(&columns);
    root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let reset = widgets::button("Reset display", &["flat"], {
        let (app, pop) = (app.clone(), pop.clone());
        move || {
            let _ = app
                .inner
                .prefs
                .borrow_mut()
                .set(SESSION_COLUMNS_KEY, SessionColumnLayout::default().value());
            if let Some(shell) = app.shell() {
                shell.pages.sessions.grouping.set(5);
            }
            app.set_show_hidden_sessions(false);
            app.render_agent_chats();
            app.refresh_saved_view_indicator();
            display_options(&app, &pop);
        }
    });
    reset.set_halign(gtk::Align::End);
    reset.set_sensitive(
        app.show_hidden_sessions()
            || layout != SessionColumnLayout::default()
            || app
                .shell()
                .is_some_and(|shell| shell.pages.sessions.grouping.get() != 5),
    );
    root.append(&reset);
    pop.set_child(Some(&root));
}
