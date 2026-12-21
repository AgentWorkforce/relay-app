//! The window's left panel outside Settings: Orchestrator, Inbox, Sessions
//! and Saved views. The Mac's `WorkspaceNavigation.swift` is the
//! reference, word for word.

use crate::models::{
    SavedSessionView, OWNER_INBOX_TITLE, SAVED_VIEW_DEFAULT, SAVED_VIEW_DELETE,
    SAVED_VIEW_NOT_BY_DEFAULT, SAVED_VIEW_OPEN_BY_DEFAULT, SIDEBAR_HOME, SIDEBAR_NO_SAVED_VIEWS,
    SIDEBAR_AGENTS, SIDEBAR_SAVED_VIEWS, SIDEBAR_SESSIONS,
};
use crate::ui::app::App;
use crate::ui::rows::{menu, on_press, MenuItems};
use crate::ui::state::Page;
use crate::ui::widgets::{self, hbox, sidebar_row, text, Callback, LabelStyle, RowExtras};
use gtk::prelude::*;
use gtk4 as gtk;

/// Whether Saved views is open; unset until the person opens or closes it,
/// when it starts closed while there are none.
const SAVED_VIEWS_OPEN: &str = "workspaceNavigation.savedViewsOpen";

impl App {
    /// Draws Orchestrator, Inbox, Sessions, Agents and Saved views into `rows`.
    pub(super) fn render_navigation(&self, rows: &gtk::Box) {
        let page = self.page();
        let views = self.saved_session_views();
        let current = (page == Page::Sessions)
            .then(|| {
                let configuration = self.session_view_configuration();
                views
                    .views
                    .iter()
                    .find(|view| view.configuration == configuration)
                    .map(|view| view.id)
            })
            .flatten();
        if self.skip_enabled() {
            // The Orchestrator's mark is bundled too, like the Mac's
            // `point.3.connected.trianglepath.dotted`: three agents, linked.
            let home = page == Page::Home;
            rows.append(&sidebar_row(
                SIDEBAR_HOME,
                RowExtras {
                    leading: Some(widgets::glyph(
                        "point.3.connected.trianglepath.dotted",
                        16,
                        if home { "accent" } else { "secondary" },
                    )),
                    selected: home,
                    ..Default::default()
                },
                self.on(|app| app.go(Page::Home)),
            ));
        }
        // No counts beside the items: the sidebar is a plain list of places.
        // Inbox's tray is bundled, like the Mac's `tray`: icon themes have no
        // inbox glyph everywhere, and a question mark reads as help.
        let inbox = page == Page::OwnerInbox;
        rows.append(&sidebar_row(
            OWNER_INBOX_TITLE,
            RowExtras {
                leading: Some(widgets::glyph(
                    "tray",
                    16,
                    if inbox { "accent" } else { "secondary" },
                )),
                selected: inbox,
                ..Default::default()
            },
            self.on(|app| app.go(Page::OwnerInbox)),
        ));
        rows.append(&sidebar_row(
            SIDEBAR_SESSIONS,
            RowExtras {
                icon: Some("view-list-symbolic"),
                selected: page == Page::Sessions && current.is_none(),
                ..Default::default()
            },
            self.on(|app| {
                app.go(Page::Sessions);
                app.set_session_search("");
            }),
        ));
        rows.append(&sidebar_row(
            SIDEBAR_AGENTS,
            RowExtras {
                icon: Some("system-users-symbolic"),
                selected: page == Page::Agents,
                ..Default::default()
            },
            self.on(|app| app.go(Page::Agents)),
        ));

        let saved_open = self
            .pref_bool(SAVED_VIEWS_OPEN)
            .unwrap_or(!views.views.is_empty());
        rows.append(
            &self.disclosure(SIDEBAR_SAVED_VIEWS, saved_open, |app, open| {
                app.set_pref_bool(SAVED_VIEWS_OPEN, open)
            }),
        );
        if saved_open {
            if views.views.is_empty() {
                let note = text(SIDEBAR_NO_SAVED_VIEWS, &["caption", "secondary"]).wrapped();
                crate::ui::zoom::margins(&note, 4, 10, 4, 10);
                rows.append(&note);
            }
            for view in &views.views {
                let is_default = views.default_id == Some(view.id);
                let row = sidebar_row(
                    &view.name,
                    RowExtras {
                        icon: Some("system-search-symbolic"),
                        selected: current == Some(view.id),
                        tag: is_default.then(|| SAVED_VIEW_DEFAULT.to_string()),
                        ..Default::default()
                    },
                    {
                        let view = view.clone();
                        self.on(move |app| app.open_saved_view(&view))
                    },
                );
                row.set_widget_name(&format!("open-saved-view-{}", view.id));
                let (app, id) = (self.downgrade(), view.id);
                let anchor = row.downgrade();
                on_press(&row, move |button, x, y| {
                    let (Some(app), Some(anchor)) = (app.upgrade(), anchor.upgrade()) else {
                        return;
                    };
                    if button == 3 {
                        menu(&anchor, Some((x, y)), app.saved_view_menu(id, is_default));
                    }
                });
                rows.append(&row);
            }
        }
    }

    /// A section heading that opens and closes the rows under it.
    fn disclosure(&self, title: &str, open: bool, toggle: fn(&App, bool)) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("sidebar-disclosure");
        widgets::action_cursor(&button);
        let content = hbox(4, &[]);
        content.append(&text(title, &["section-title"]));
        content.append(&widgets::icon(
            if open {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            },
            10,
        ));
        button.set_child(Some(&content));
        crate::ui::zoom::margins(&button, 22, 0, 0, 0);
        widgets::name(
            &button,
            &format!("{title}, {}", if open { "Expanded" } else { "Collapsed" }),
        );
        let flip = self.on(move |app| {
            toggle(app, !open);
            app.render_sidebar();
        });
        button.connect_clicked(move |_| flip());
        button
    }

    /// Shows Sessions through a saved view.
    fn open_saved_view(&self, view: &SavedSessionView) {
        self.go(Page::Sessions);
        if let Err(error) = self.apply_session_view(view) {
            self.update_state(|state| state.page_error = Some(error));
        }
        self.render_sidebar();
    }

    fn saved_view_menu(&self, id: u64, is_default: bool) -> MenuItems {
        let set_default = move |app: &App, value: Option<u64>| {
            let mut views = app.saved_session_views();
            views.set_default(value);
            if let Err(error) = app.store_saved_session_views(&views) {
                app.update_state(|state| state.page_error = Some(error));
            }
            app.render_sidebar();
        };
        let mut items: MenuItems = Vec::new();
        let toggle: Callback = if is_default {
            Box::new(self.on(move |app| set_default(app, None)))
        } else {
            Box::new(self.on(move |app| set_default(app, Some(id))))
        };
        items.push((
            if is_default {
                SAVED_VIEW_NOT_BY_DEFAULT
            } else {
                SAVED_VIEW_OPEN_BY_DEFAULT
            }
            .to_string(),
            Some(toggle),
        ));
        let delete: Callback = Box::new(self.on(move |app| {
            let mut views = app.saved_session_views();
            views.delete(id);
            if let Err(error) = app.store_saved_session_views(&views) {
                app.update_state(|state| state.page_error = Some(error));
            }
            app.render_sidebar();
        }));
        items.push((SAVED_VIEW_DELETE.to_string(), Some(delete)));
        items
    }

    fn pref_bool(&self, key: &str) -> Option<bool> {
        self.prefs().get(key).and_then(|value| value.as_bool())
    }

    fn set_pref_bool(&self, key: &str, value: bool) {
        if let Err(error) = self.inner.prefs.borrow_mut().set(key, value.into()) {
            eprintln!("Agent Relay could not save {key}: {error}");
        }
    }
}
