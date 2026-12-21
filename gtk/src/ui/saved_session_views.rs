//! One saved-view menu beside the session search bar.
use super::{
    app::App,
    widgets::{self, button, hbox, text, vbox},
};
use crate::models::{
    SavedSessionView, SavedSessionViews, SessionColumnLayout, SessionViewConfiguration,
    SAVED_SESSION_VIEWS_KEY, SESSION_COLUMNS_KEY,
};
use gtk4::{self as gtk, prelude::*};

impl App {
    /// The column layout a saved view stores and restores, kept as saved.
    pub fn session_columns(&self) -> SessionColumnLayout {
        SessionColumnLayout::from_value(self.prefs().get(SESSION_COLUMNS_KEY))
    }
    pub fn saved_session_views(&self) -> SavedSessionViews {
        match self.prefs().get(SAVED_SESSION_VIEWS_KEY) {
            Some(value) => SavedSessionViews::from_value(Some(value)),
            // By thread (5) with the default sort, as Sessions opens.
            None => SavedSessionViews::starting(
                5,
                Default::default(),
                self.session_columns().value(),
            ),
        }
    }
    pub fn store_saved_session_views(&self, views: &SavedSessionViews) -> Result<(), String> {
        let result = self
            .inner
            .prefs
            .borrow_mut()
            .set(
                SAVED_SESSION_VIEWS_KEY,
                serde_json::to_value(views).unwrap(),
            )
            .map_err(|_| "Could not save views. Please try again.".to_owned());
        if result.is_ok() {
            self.refresh_saved_view_indicator();
            self.render_sidebar();
        }
        result
    }
    pub fn session_view_configuration(&self) -> SessionViewConfiguration {
        let shell = self.shell();
        SessionViewConfiguration {
            search: self.with_state(|state| state.session_search.clone()),
            grouping: shell
                .as_ref()
                .map(|s| s.pages.sessions.grouping.get())
                .unwrap_or(0),
            sort: shell
                .as_ref()
                .map(|s| s.pages.sessions.sort.get())
                .unwrap_or_default(),
            columns: self.session_columns().value(),
            show_hidden: self.show_hidden_sessions(),
        }
    }
    pub fn apply_session_view(&self, view: &SavedSessionView) -> Result<(), String> {
        let config = &view.configuration;
        {
            let mut prefs = self.inner.prefs.borrow_mut();
            prefs
                .set(SESSION_COLUMNS_KEY, config.layout().value())
                .map_err(|e| e.to_string())?;
            prefs
                .set("showHiddenSessions.v1", config.show_hidden.into())
                .map_err(|e| e.to_string())?;
        }
        if let Some(shell) = self.shell() {
            shell.pages.sessions.grouping.set(config.grouping.min(6));
            shell.pages.sessions.sort.set(
                if self
                    .bridge()
                    .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME)
                    && config.sort.column == crate::models::LocalSessionSortColumn::Reasoning
                {
                    crate::models::LocalSessionSort::default()
                } else {
                    config.sort
                },
            );
        }
        self.update_state(|state| {
            state.session_search = config.search.clone();
            state.session_selection.clear();
        });
        self.session_query_changed();
        self.refresh_uploader(true);
        self.update_tray();
        self.render_sessions();
        Ok(())
    }
}

pub(super) struct SavedViewControls {
    pub root: gtk::Box,
    pub button: gtk::MenuButton,
}
impl SavedViewControls {
    pub fn build(app: &App) -> Self {
        let root = hbox(8, &[]);
        root.append(&button(
            "Reset",
            &["flat"],
            app.on(|app| {
                let views = app.saved_session_views();
                let view = views.default_view().cloned().unwrap_or(SavedSessionView {
                    id: 0,
                    name: String::new(),
                    configuration: SessionViewConfiguration {
                        search: String::new(),
                        grouping: 5,
                        sort: Default::default(),
                        columns: SessionColumnLayout::default().value(),
                        show_hidden: false,
                    },
                });
                let _ = app.apply_session_view(&view);
            }),
        ));
        let button = gtk::MenuButton::new();
        button.add_css_class("flat");
        button.set_label("Save view");
        button.set_widget_name("saved-session-views");
        widgets::name(&button, "Save view");
        widgets::action_cursor(&button);
        let pop = gtk::Popover::new();
        pop.add_css_class("session-popover");
        button.set_popover(Some(&pop));
        let weak = app.downgrade();
        pop.connect_show(move |pop| {
            if let Some(app) = weak.upgrade() {
                save_form(&app, pop);
            }
        });
        root.append(&button);
        let controls = Self { root, button };
        controls.update(app);
        controls
    }
    pub fn update(&self, app: &App) {
        let current = app.session_view_configuration();
        let base = SessionViewConfiguration {
            search: String::new(),
            grouping: 5,
            sort: Default::default(),
            columns: SessionColumnLayout::default().value(),
            show_hidden: false,
        };
        let matched = app
            .saved_session_views()
            .views
            .iter()
            .any(|view| view.configuration == current);
        self.root.set_visible(current != base && !matched);
    }
}

fn save_form(app: &App, pop: &gtk::Popover) {
    let content = vbox(14, &[]);
    widgets::pad(&content, 20, Some(20), None);
    content.set_size_request(340, -1);
    content.append(&text("Save current view", &["row-title"]));
    let description = text(
        "Keep this search, grouping, sort order, columns, and hidden-session display.",
        &["caption"],
    );
    description.set_wrap(true);
    description.set_max_width_chars(44);
    content.append(&description);
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some("View name"));
    name.set_widget_name("saved-view-name");
    widgets::name(&name, "View name");
    content.append(&name);
    let error = text("", &["caption"]);
    error.set_wrap(true);
    error.set_visible(false);
    content.append(&error);
    let default = gtk::CheckButton::with_label("Make default");
    default.set_tooltip_text(Some("Open this view when the app starts"));
    default.set_widget_name("saved-view-default");
    content.append(&default);
    let actions = hbox(8, &[]);
    let pop_weak = pop.downgrade();
    actions.append(&button("Cancel", &["cloud-control"], move || {
        if let Some(pop) = pop_weak.upgrade() {
            pop.popdown();
        }
    }));
    let spacer = hbox(0, &[]);
    spacer.set_hexpand(true);
    actions.append(&spacer);
    let weak = app.downgrade();
    let pop_weak = pop.downgrade();
    let input = name.clone();
    let toggle = default.clone();
    let feedback = error.clone();
    let save = button("Save", &["primary"], move || {
        if let Some(app) = weak.upgrade() {
            let mut views = app.saved_session_views();
            if views
                .save(
                    &input.text(),
                    app.session_view_configuration(),
                    toggle.is_active(),
                )
                .is_none()
            {
                return;
            }
            match app.store_saved_session_views(&views) {
                Ok(()) => {
                    if let Some(pop) = pop_weak.upgrade() {
                        pop.popdown();
                    }
                }
                Err(message) => {
                    feedback.set_text(&message);
                    feedback.set_visible(true);
                }
            }
        }
    });
    save.set_widget_name("confirm-save-session-view");
    save.set_sensitive(false);
    let weak = app.downgrade();
    let save_weak = save.downgrade();
    name.connect_changed(move |entry| {
        if let (Some(app), Some(save)) = (weak.upgrade(), save_weak.upgrade()) {
            let valid = app.saved_session_views().can_save(&entry.text());
            save.set_sensitive(valid);
            error.set_text("A view with this name already exists.");
            error.set_visible(!entry.text().trim().is_empty() && !valid);
        }
    });
    let save_weak = save.downgrade();
    name.connect_activate(move |_| {
        if let Some(save) = save_weak.upgrade() {
            if save.is_sensitive() {
                save.emit_clicked();
            }
        }
    });
    actions.append(&save);
    content.append(&actions);
    pop.set_child(Some(&content));
    name.grab_focus();
}
