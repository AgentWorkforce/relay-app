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
    let root = vbox(12, &[]);
    widgets::pad(&root, 16, None, None);
    crate::ui::zoom::size(&root, 300, -1);
    let row = hbox(12, &[]);
    let title = text("Grouping", &[]);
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
    let hidden = gtk::CheckButton::with_label("Show hidden sessions");
    hidden.set_active(app.show_hidden_sessions());
    let weak = app.downgrade();
    hidden.connect_toggled(move |choice| {
        if let Some(app) = weak.upgrade() {
            app.set_show_hidden_sessions(choice.is_active());
        }
    });
    root.append(&hidden);
    root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    root.append(&text("Columns", &["secondary"]));
    let layout = app.session_columns();
    for column in SessionColumn::ALL.into_iter().filter(|column| {
        ![
            SessionColumn::Session,
            SessionColumn::Status,
            SessionColumn::Updated,
            SessionColumn::Relay,
            SessionColumn::Upload,
        ]
        .contains(column)
    }) {
        let choice = gtk::CheckButton::with_label(column.title());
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
        root.append(&choice);
    }
    root.append(&widgets::button("Reset display", &["flat"], {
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
            app.render_agent_chats();
            display_options(&app, &pop);
        }
    }));
    pop.set_child(Some(&root));
}
