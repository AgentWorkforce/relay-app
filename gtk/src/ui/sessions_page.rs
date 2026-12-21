//! Sessions' state beside the agent chats (`super::agent_chats`): the
//! header's search and saved view, the order and filters the chats are
//! read in, the open session's sidebar, and the session upload actions
//! that sidebar and Settings use.

use super::app::App;
use super::desktop::Confirmation;
use super::session_controls::SessionControls;
use super::widgets::{self, hbox, icon, text, vbox, LabelStyle};
use crate::models::{
    capture_is_active, merge_local_sessions, session_key, upload_stages, LocalSessionQuery,
    LocalSessionRow, LocalSessionSearchCache, LocalSessionSort, SessionActivityIndex,
    SessionUploadState, StageState, UploadSummary,
};
use agent_relay_desktop_core::contract::account::SessionKeysParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::time::Duration;

mod glyphs;
mod paging;
mod policy;
mod titles;
use glyphs::{stage_glyph, state_color};

/// Sessions' parts that outlive a redraw.
pub struct SessionsPage {
    /// The open session's sidebar, shown in Chat's details.
    pub transcript: super::transcript::TranscriptPage,
    toolbar: RefCell<Option<SessionControls>>,
    search_results: RefCell<Option<glib::SourceId>>,
    search_data: RefCell<LocalSessionSearchCache>,
    /// The search editor, in the header's search popover.
    pub search: gtk::SearchEntry,
    pub syncing_search: Cell<bool>,
    /// A saved view's grouping, kept so saving a view stores it unchanged.
    pub(super) grouping: Cell<u32>,
    /// The order the sessions are read in.
    pub(super) sort: Cell<LocalSessionSort>,
    /// "N sessions on this machine", in the status bar.
    pub count: gtk::Label,
}

impl SessionsPage {
    pub(super) fn open_search(&self) {
        if let Some(toolbar) = self.toolbar.borrow().as_ref() {
            toolbar.open_search();
        }
    }

    pub(super) fn schedule_search_results(&self, app: &App) {
        if let Some(previous) = self.search_results.borrow_mut().take() {
            previous.remove();
        }
        let weak = app.downgrade();
        let pending = glib::timeout_add_local_once(Duration::from_millis(80), move || {
            if let Some(app) = weak.upgrade() {
                if let Some(shell) = app.shell() {
                    shell.pages.sessions.search_results.borrow_mut().take();
                }
                app.refresh_uploader(true);
                app.render_sessions();
            }
        });
        *self.search_results.borrow_mut() = Some(pending);
    }

    pub fn build() -> SessionsPage {
        let transcript = super::transcript::TranscriptPage::build();
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some("Search sessions… title:Foo, is:active"));
        // This editor lives in the search popover. Its trigger fills the
        // shared header, as on macOS.
        search.set_hexpand(false);
        search.set_width_chars(36);
        search.set_max_width_chars(60);
        widgets::name(&search, "Search sessions");
        let count = text("", &["caption"]);
        SessionsPage {
            transcript,
            toolbar: RefCell::default(),
            search_results: RefCell::default(),
            search_data: RefCell::default(),
            search,
            syncing_search: Cell::new(false),
            grouping: Cell::new(5),
            sort: Cell::new(LocalSessionSort::default()),
            count,
        }
    }
}

/// A compact status glyph with a short hover label and an upward upload sweep.
pub(super) fn status_cell(state: SessionUploadState, requesting: bool, stopping: bool) -> gtk::Box {
    // A session being switched on reads as preparing until the core
    // answers, as the Mac's `uploadState(for:)`.
    let state = if requesting {
        SessionUploadState::Preparing
    } else {
        state
    };
    let (symbol, title, color) = if stopping {
        ("stop.circle", "Deleting…", "secondary")
    } else {
        (state.symbol(), state.icon_title(), state_color(state))
    };
    let cell = vbox(0, &["session-status-icon"]);
    super::zoom::size(&cell, 28, -1);
    cell.set_valign(gtk::Align::Center);
    cell.set_tooltip_text(Some(title));
    widgets::name(&cell, title);
    let glyph = if state == SessionUploadState::Uploading && !stopping {
        widgets::upload_activity_icon(14).upcast::<gtk::Widget>()
    } else {
        let glyph = widgets::glyph(symbol, 14, color);
        if !stopping {
            glyph.set_opacity(match state {
                SessionUploadState::Local => 0.45,
                SessionUploadState::Uploaded => 0.8,
                _ => 1.0,
            });
        }
        glyph
    };
    glyph.set_halign(gtk::Align::Center);
    cell.append(&glyph);
    cell
}

impl App {
    /// Connects the page's own controls; built once with the shell.
    pub(super) fn connect_sessions_page(&self, page: &SessionsPage, shortcut_root: &gtk::Box) {
        self.restore_default_query_view(page);
        self.connect_transcript(&page.transcript);
        let shortcut = gtk::EventControllerKey::new();
        shortcut.set_name(Some("session-search-shortcut"));
        shortcut.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = self.downgrade();
        shortcut.connect_key_pressed(move |controller, key, _, modifiers| {
            if key != gtk::gdk::Key::slash
                || modifiers.intersects(
                    gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK,
                )
            {
                return glib::Propagation::Proceed;
            }
            let editing = controller
                .widget()
                .and_then(|widget| widget.root())
                .and_then(|root| root.focus())
                .is_some_and(|focus| {
                    focus.is::<gtk::Text>()
                        || focus.is::<gtk::TextView>()
                        || focus.is::<gtk::Entry>()
                });
            if editing {
                return glib::Propagation::Proceed;
            }
            if let Some(app) = weak.upgrade() {
                if app.page() != super::state::Page::Sessions {
                    return glib::Propagation::Proceed;
                }
                app.focus_search();
            }
            glib::Propagation::Stop
        });
        shortcut_root.add_controller(shortcut);
        let weak = self.downgrade();
        page.search.connect_changed(move |entry| {
            if let Some(app) = weak.upgrade() {
                if app
                    .shell()
                    .is_some_and(|shell| !shell.pages.sessions.syncing_search.get())
                {
                    app.set_session_search(&entry.text());
                }
            }
        });
    }

    /// The local sessions the search, the hidden sessions and the order
    /// leave, as the agent chats list them: this computer's sessions merged
    /// with what Cloud knows of them, or the core's query page.
    pub fn session_rows(&self) -> Vec<LocalSessionRow> {
        let Some(shell) = self.shell() else {
            return Vec::new();
        };
        let page = &shell.pages.sessions;
        let hidden_sessions = self.hidden_sessions();
        let show_hidden = self.show_hidden_sessions();
        self.with_state(|state| {
            let activity = SessionActivityIndex::new(&state.archived_agents, &state.roster)
                .with_archive_snapshot(state.session_query.archived_keys.as_ref());
            let query = LocalSessionQuery::new(&state.session_search);
            let data = page.search_data.borrow_mut().get(
                &state.sessions,
                state
                    .session_query
                    .local_sessions
                    .as_deref()
                    .unwrap_or(&state.local_sessions),
            );
            let mut rows = data
                .rows
                .iter()
                .cloned()
                .map(|row| titles::with_optimistic_title(state, row))
                .filter(|row| {
                    (show_hidden || !hidden_sessions.contains(&row.key()))
                        && query.matches(
                            row,
                            row.upload
                                .as_ref()
                                .map(|s| SessionUploadState::of(s, state.status.as_ref())),
                        )
                })
                .collect::<Vec<_>>();
            page.sort.get().sort(
                &mut rows,
                |row| Some(activity.activity(row).into()),
                |row| row.relay.as_ref().map(|s| state.presence_of(s).is_on()),
                |row| {
                    row.upload.as_ref().map(|s| {
                        !state.stopping.contains(&session_key(s))
                            && (s.included || state.requesting.contains(&session_key(s)))
                    })
                },
            );
            rows
        })
    }

    /// Redraws what shows the sessions: the open session's sidebar, the
    /// header's search, the status bar's count and the agent chats.
    pub fn render_sessions(&self) {
        self.render_transcript_controls();
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions;
        self.render_session_controls(page);
        self.reconcile_native_session_titles();
        self.refresh_session_title_cells();
        page.count
            .set_text(&self.with_state(|state| state.local_session_count_text()));
        if self.page() == super::state::Page::Sessions {
            self.render_agent_chats();
        }
        // Re-check after layout, including when the search leaves too few
        // chats to scroll or a refresh was in flight at the end of the list.
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.load_more_sessions_if_needed();
            }
        });
    }

    pub(super) fn refresh_saved_view_indicator(&self) {
        if let Some(shell) = self.shell() {
            if let Some(toolbar) = shell.pages.sessions.toolbar.borrow().as_ref() {
                toolbar.update_saved_view(self);
            }
        }
    }

    pub(super) fn set_session_query_filter(&self, field: &str, value: &str) {
        let query = self.with_state(|state| {
            LocalSessionQuery::new(&state.session_search).applying_filter(field, value)
        });
        self.set_session_search(&query);
    }

    pub(super) fn render_session_controls(&self, page: &SessionsPage) {
        let (search, data, facets) = self.with_state(|state| {
            (
                state.session_search.clone(),
                page.search_data.borrow_mut().get(
                    &state.sessions,
                    state
                        .session_query
                        .local_sessions
                        .as_deref()
                        .unwrap_or(&state.local_sessions),
                ),
                state.session_query.facets.clone(),
            )
        });
        if page.search.text().as_str() != search {
            page.syncing_search.set(true);
            page.search.set_text(&search);
            page.syncing_search.set(false);
        }
        let query = LocalSessionQuery::new(&search);
        if let Some(shell) = self.shell() {
            let on = crate::models::session_quick_filters_on(&search);
            shell.agent_chats.filter_count.set_label(&on.to_string());
            shell.agent_chats.filter_count.set_visible(on > 0);
        }
        if page.toolbar.borrow().is_none() {
            let toolbar = SessionControls::build(self, &page.search);
            if let Some(shell) = self.shell() {
                shell.agent_chats.search_controls.prepend(&toolbar.root);
            }
            *page.toolbar.borrow_mut() = Some(toolbar);
        }
        let core_query = self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME);
        if let Some(toolbar) = page.toolbar.borrow().as_ref() {
            toolbar.update(
                self,
                &query,
                facets
                    .as_ref()
                    .map(|f| f.harnesses.as_slice())
                    .unwrap_or(if core_query { &[] } else { &data.sources }),
                facets
                    .as_ref()
                    .map(|f| f.projects.as_slice())
                    .unwrap_or(if core_query { &[] } else { &data.projects }),
            );
        }
    }

    /// Each session has an independent request loop; the newest intent is
    /// reflected immediately and serialized behind any in-flight call for it.
    /// Confirmation leaves the switch and all other rows interactive until accepted.
    pub fn request_upload_change(&self, keys: Vec<String>, include: bool) {
        if include {
            self.change_uploads(keys, true);
            return;
        }
        if !self.with_state(|state| state.can_delete_from_cloud()) {
            return;
        }
        let generation = self.with_state(|state| state.generation);
        let (title, detail) = if keys.len() == 1 {
            ("Delete cloud copy?", "This removes the uploaded copy of this session and its subagents from Cloud and stops future uploads. Your local history stays on this machine. This session also leaves Agent Relay, including if you put it on the relay yourself. Turn Upload on again to upload a new copy.")
        } else {
            ("Delete the Cloud copies?", "")
        };
        let many = format!(
            "Turning uploads off deletes these {} sessions from Cloud. They stay on this machine and leave the relay.",
            keys.len()
        );
        let detail = if detail.is_empty() { many.as_str() } else { detail };
        let answer =
            self.confirm(Confirmation::new(title, detail, "Delete from Cloud").destructive());
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if let (true, Some(app)) = (answer.await, weak.upgrade()) {
                if app.with_state(|state| state.generation) == generation {
                    app.change_uploads(keys, false);
                }
            }
        });
    }

    pub fn change_uploads(&self, keys: Vec<String>, include: bool) {
        if include {
            self.update_state(|s| {
                s.session_query
                    .hidden_confirmed
                    .retain(|key| !keys.contains(key))
            });
        }
        let keys: Vec<_> = keys
            .into_iter()
            .filter(|key| !include || !self.session_hidden(key))
            .collect();
        if keys.is_empty() || self.with_state(|state| state.sessions_read_only()) {
            return;
        }
        let start = self.update_state(|state| {
            let mut start = Vec::new();
            for key in keys {
                state.upload_errors.remove(&key);
                if include {
                    state.requesting.insert(key.clone());
                    state.stopping.remove(&key);
                } else {
                    state.stopping.insert(key.clone());
                    state.requesting.remove(&key);
                }
                if state.busy_uploads.insert(key.clone()) {
                    start.push(key);
                }
            }
            state.upload_selection_revision += 1;
            start
        });
        self.refresh_presentation_query();
        self.render_sessions();
        for key in start {
            self.drive_upload(key, false);
        }
    }

    fn drive_upload(&self, key: String, reconcile: bool) {
        let (include, confirmed) = self.with_state(|state| {
            (
                state.requesting.contains(&key),
                state
                    .sessions
                    .iter()
                    .find(|s| session_key(s) == key)
                    .map(|s| s.included),
            )
        });
        // Upload exclusion does not prove the Cloud copy was deleted.
        if include && !reconcile && confirmed == Some(true) {
            self.finish_upload(&key);
            return;
        }
        let params = SessionKeysParams {
            session_keys: vec![key.clone()],
        };
        let finished = move |app: &App, error: Option<crate::bridge::CoreError>| {
            let again = app.update_state(|state| {
                let changed = state.requesting.contains(&key) != include;
                if let Some(error) = error {
                    if !changed {
                        state.upload_errors.insert(key.clone(), error.message);
                    }
                } else {
                    state.upload_selection_revision += 1;
                    if let Some(row) = state.sessions.iter_mut().find(|s| session_key(s) == key) {
                        row.included = include;
                        row.status = if include {
                            agent_relay_desktop_core::contract::account::UploadShareStatus::Shared
                        } else {
                            agent_relay_desktop_core::contract::account::UploadShareStatus::NotShared
                        };
                    }
                    // Keep the bulk selection so the next switch click applies to the same rows.
                }
                changed
            });
            if again {
                app.drive_upload(key, true);
            } else {
                app.finish_upload(&key);
            }
        };
        if include {
            self.view_call::<agent_relay_desktop_core::contract::method::UploaderSessionsInclude>(
                params,
                move |app, result| finished(app, result.err()),
            );
        } else {
            self.view_call::<agent_relay_desktop_core::contract::method::UploaderSessionsDelete>(
                params,
                move |app, result| finished(app, result.err()),
            );
        }
    }

    /// Reading, collecting and uploading as a checklist.
    pub(super) fn stages_view(&self) -> gtk::Box {
        let (stages, busy, action_error) = self.with_state(|state| {
            let account = state.account();
            let capture = account.progress.as_ref();
            let preparing = account.phase.as_deref() == Some("preparing_local_sessions")
                || capture.is_some_and(capture_is_active);
            let summary = state
                .status
                .as_ref()
                .map(|status| UploadSummary::new(status, &state.sessions, state.requesting.len()));
            let stages = upload_stages(
                !state.sessions.is_empty() || state.sessions_refreshed.is_some(),
                state.sessions.len(),
                state
                    .sessions
                    .iter()
                    .filter(|session| session.included)
                    .count(),
                preparing,
                capture,
                state.status.as_ref(),
                summary.as_ref(),
                state.pending_stage_action(),
            );
            (stages, state.busy, state.upload_action_error.clone())
        });
        let holder = vbox(12, &[]);
        for stage in stages {
            let row = hbox(10, &[]);
            let (glyph, class) = stage_glyph(stage.state);
            let image = icon(glyph, 14);
            image.add_css_class(class);
            image.set_valign(gtk::Align::Start);
            row.append(&image);
            let words = vbox(4, &[]);
            words.set_hexpand(true);
            let line = hbox(8, &[]);
            let title = text(stage.title, &["settings-row-title"]);
            title.set_hexpand(true);
            line.append(&title);
            if stage.state == StageState::Active {
                let bar = gtk::ProgressBar::new();
                super::zoom::size(&bar, 80, -1);
                bar.set_valign(gtk::Align::Center);
                widgets::name(&bar, stage.title);
                match stage.fraction {
                    Some(fraction) => bar.set_fraction(fraction),
                    None => {
                        bar.pulse();
                        let weak = bar.downgrade();
                        glib::timeout_add_local(Duration::from_millis(150), move || {
                            match weak.upgrade() {
                                Some(bar) => {
                                    bar.pulse();
                                    glib::ControlFlow::Continue
                                }
                                None => glib::ControlFlow::Break,
                            }
                        });
                    }
                }
                line.append(&bar);
            }
            words.append(&line);
            words.append(&text(&stage.detail, &["caption"]).wrapped());
            if let Some(action) = stage.action {
                words.append(&self.stage_action(action, busy, action_error.as_deref()));
            }
            row.append(&words);
            holder.append(&row);
        }
        holder
    }
}
