//! The sessions Ask field and Display popover.
use super::*;

const GROUPS: [&str; 7] = [
    "By thread",
    "No grouping",
    "Agent tool",
    "Project",
    "Status",
    "Machine",
    "Week",
];
// Keep stored saved-view indices stable while matching the macOS menu order.
const GROUP_VALUES: [u32; 7] = [5, 0, 1, 2, 3, 6, 4];

fn watch_table_width(app: &App, panel: &AgentChatsPanel) {
    let weak = app.downgrade();
    let previous = std::cell::RefCell::new(None);
    let geometry = std::cell::Cell::new(None);
    panel.root.add_tick_callback(move |root, _| {
        let zoom = crate::ui::zoom::current();
        let width = (root.width() as f64 / zoom.factor()).round() as i32;
        if width <= 0 || geometry.replace(Some((width, zoom))) == Some((width, zoom)) {
            return gtk::glib::ControlFlow::Continue;
        }
        let Some(app) = weak.upgrade() else {
            return gtk::glib::ControlFlow::Break;
        };
        let layout = app.session_columns().presented(width);
        let key = resize_key(&layout);
        let changed = previous.borrow().as_ref() != Some(&key);
        if changed {
            previous.replace(Some(key));
            app.render_agent_chats();
        } else if let Some(shell) = app.shell() {
            super::resize_flexible_cells(&shell.agent_chats, &layout);
        }
        gtk::glib::ControlFlow::Continue
    });
}

fn resize_key(
    layout: &SessionColumnLayout,
) -> (Vec<(SessionColumn, i32)>, bool, crate::prefs::UiZoom) {
    let shape = layout
        .visible()
        .into_iter()
        .map(|column| {
            (
                column,
                if Some(column) == layout.expanding_column() {
                    0
                } else {
                    layout.width(column)
                },
            )
        })
        .collect();
    (
        shape,
        layout.hides_upload_label(),
        crate::ui::zoom::current(),
    )
}

pub(in crate::ui::agent_chats) fn connect(app: &App, panel: &AgentChatsPanel) {
    watch_table_width(app, panel);
    let ask = gtk::Entry::new();
    ask.set_hexpand(true);
    ask.set_placeholder_text(Some("Ask the Orchestrator about these sessions…"));
    widgets::name(&ask, "Ask the Orchestrator about these sessions");
    let draft_owner = track_ask_owner(app, &ask);
    let card = crate::ui::orchestrator_ask::InlineCard::build();
    app.connect_inline_card(&card);
    let area = widgets::vbox(8, &[]);
    area.set_hexpand(true);
    area.append(&ask);
    area.append(&card.root);
    let send = std::rc::Rc::new(app.on({
        let (ask, card) = (ask.clone(), card.clone());
        move |app| {
            if draft_owner.borrow().as_ref()
                != Some(&(
                    app.projects_identity(),
                    app.with_state(|state| state.generation),
                ))
            {
                ask.set_text("");
                return;
            }
            let question = ask.text().trim().to_string();
            if question.is_empty() || !app.skip_enabled() {
                return;
            }
            let filter = app.with_state(|state| state.session_search.clone());
            let title = if filter.is_empty() { "All sessions".to_string() } else { filter.clone() };
            let scope = crate::models::OrchestratorScope {
                kind: "Sessions".into(),
                title: title.clone(),
                reference: format!("[Sessions filter: {title}]"),
            };
            let Some(shell) = app.shell() else {
                return;
            };
            let visible = shell.agent_chats.keys.borrow().clone();
            let rows: Vec<_> = app
                .session_rows()
                .into_iter()
                .filter(|row| visible.contains(&row.key()) && !app.session_hidden(&row.key()))
                .take(60)
                .collect();
            let context = crate::models::skip_sessions_page(&rows, &filter, chrono::Utc::now().timestamp_millis()).text;
            shell
                .skip
                .captured_session_keys
                .borrow_mut()
                .insert(scope.reference.clone(), rows.iter().map(|row| row.key()).collect());
            let asked = app.ask_inline(&card, crate::ui::orchestrator_ask::InlineQuestion {
                question: &question,
                subtitle: title,
                scope,
                context,
                about: String::new(),
                thinking: "Looking at these sessions…",
            });
            if asked {
                ask.set_text("");
            }
        }
    }));
    let action = send.clone();
    ask.connect_activate(move |_| action());
    panel.toolbar.append(&area);
    panel.search_controls.append(&filter_menu(app, panel));
    // The Orchestrator, between Filter and Display, opens the question.
    let toggle = panel.ask_toggle.clone();
    toggle.set_child(Some(&widgets::glyph("point.3.connected.trianglepath.dotted", 14, "secondary")));
    toggle.add_css_class("flat");
    toggle.set_tooltip_text(Some("Ask the Orchestrator about these sessions"));
    widgets::name(&toggle, "Ask the Orchestrator about these sessions");
    widgets::action_cursor(&toggle);
    let (toolbar, field, card) = (panel.toolbar.clone(), ask.clone(), card.clone());
    toggle.connect_toggled(move |toggle| {
        toolbar.set_visible(toggle.is_active());
        if toggle.is_active() {
            field.grab_focus();
        } else {
            crate::ui::orchestrator_ask::dismiss_inline(&card);
        }
    });
    panel.search_controls.append(&toggle);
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

type AskOwner = std::rc::Rc<std::cell::RefCell<Option<(String, u64)>>>;

fn track_ask_owner(app: &App, ask: &gtk::Entry) -> AskOwner {
    let draft_owner: AskOwner = std::rc::Rc::default();
    let owner = draft_owner.clone();
    let weak = app.downgrade();
    ask.connect_changed(move |field| {
        if field.text().is_empty() {
            owner.replace(None);
        } else if owner.borrow().is_none() {
            if let Some(app) = weak.upgrade() {
                owner.replace(Some((
                    app.projects_identity(),
                    app.with_state(|state| state.generation),
                )));
            }
        }
    });
    draft_owner
}

/// Filter beside the search, as the Mac's `SessionFilterMenu`: each entry
/// toggles its tag in the search, and a badge counts the ones on.
fn filter_menu(app: &App, panel: &AgentChatsPanel) -> gtk::MenuButton {
    use crate::models::SESSIONS_FILTER;
    let menu = gtk::MenuButton::new();
    menu.add_css_class("flat");
    menu.set_widget_name("session-filter-menu");
    let label = hbox(6, &[]);
    label.append(&widgets::icon("view-list-symbolic", 14));
    label.append(&text(SESSIONS_FILTER, &[]));
    panel.filter_count.set_visible(false);
    label.append(&panel.filter_count);
    menu.set_child(Some(&label));
    widgets::name(&menu, SESSIONS_FILTER);
    let pop = gtk::Popover::new();
    menu.set_popover(Some(&pop));
    let weak = app.downgrade();
    pop.connect_show(move |pop| {
        if let Some(app) = weak.upgrade() {
            filter_options(&app, pop);
        }
    });
    menu
}

fn filter_options(app: &App, pop: &gtk::Popover) {
    use crate::models::{LocalSessionQuery, SESSION_QUICK_FILTERS};
    let root = vbox(0, &["session-filter-options"]);
    widgets::pad(&root, 4, Some(4), None);
    crate::ui::zoom::size(&root, 220, -1);
    let search = app.with_state(|state| state.session_search.clone());
    let query = LocalSessionQuery::new(&search);
    for (title, field, value) in SESSION_QUICK_FILTERS {
        let weak = app.downgrade();
        let popover = pop.downgrade();
        let row = widgets::button("", &["session-filter-option"], move || {
            let (Some(app), Some(pop)) = (weak.upgrade(), popover.upgrade()) else {
                return;
            };
            let next = app.with_state(|state| {
                LocalSessionQuery::suggesting(&state.session_search, field, value)
            });
            app.set_session_search(&next);
            filter_options(&app, &pop);
        });
        widgets::name(&row, title);
        let line = hbox(9, &[]);
        crate::ui::zoom::size(&line, -1, 31);
        let marker: gtk::Widget = match value {
            "active" => {
                let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                dot.add_css_class("dot");
                dot.add_css_class("dot-green");
                dot.set_valign(gtk::Align::Center);
                dot.set_halign(gtk::Align::Center);
                dot.upcast()
            }
            "on-relay" => widgets::icon("network-wireless-symbolic", 12).upcast(),
            _ => widgets::icon("computer-symbolic", 12).upcast(),
        };
        crate::ui::zoom::size(&marker, 16, -1);
        line.append(&marker);
        let name = text(title, &[]);
        name.set_hexpand(true);
        name.set_xalign(0.0);
        line.append(&name);
        let check = widgets::icon("object-select-symbolic", 12);
        check.set_opacity(if query.contains_selection(field, value) { 1.0 } else { 0.0 });
        line.append(&check);
        row.set_child(Some(&line));
        root.append(&row);
    }
    pop.set_child(Some(&root));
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
    let current = app
        .shell()
        .map(|s| s.pages.sessions.grouping.get())
        .unwrap_or(5);
    grouping.set_selected(
        GROUP_VALUES
            .iter()
            .position(|value| *value == current)
            .unwrap_or(0) as u32,
    );
    let weak = app.downgrade();
    grouping.connect_selected_notify(move |choice| {
        if let Some(app) = weak.upgrade() {
            if let Some(shell) = app.shell() {
                shell.pages.sessions.grouping.set(
                    GROUP_VALUES
                        .get(choice.selected() as usize)
                        .copied()
                        .unwrap_or(5),
                );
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
    let hidden_note = text(
        "Some columns are hidden until the window is wider.",
        &["caption", "secondary"],
    )
    .wrapped();
    hidden_note.set_visible(temporarily_hidden(app, &layout));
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
        let hidden_note = hidden_note.clone();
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
                hidden_note.set_visible(temporarily_hidden(&app, &layout));
                app.refresh_saved_view_indicator();
            }
        });
        chips.insert(&choice, -1);
    }
    columns.append(&chips);
    columns.append(&hidden_note);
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

fn temporarily_hidden(app: &App, layout: &SessionColumnLayout) -> bool {
    let width = app
        .shell()
        .map(|shell| {
            (shell.agent_chats.root.width() as f64 / crate::ui::zoom::current().factor()).round()
                as i32
        })
        .unwrap_or(0);
    let shown = layout.presented(width).visible();
    layout
        .visible()
        .iter()
        .any(|column| !shown.contains(column))
}
