use super::*;
use gtk4::prelude::*;

impl App {
    // A slow status read cannot delay history invalidations or pagination.
    pub(super) fn refresh_upload_sessions(&self) {
        if self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME)
        {
            self.refresh_session_query();
        } else {
            self.refresh_legacy_upload_sessions();
        }
    }
    fn refresh_legacy_upload_sessions(&self) {
        let request = self.update_state(|state| {
            if state.busy || state.refreshing_sessions {
                state.stale_sessions = true;
                return None;
            }
            state.stale_sessions = false;
            state.refreshing_sessions = true;
            Some((
                state.generation,
                state.session_query.limit,
                state.upload_selection_revision,
                state.title_write_revision,
            ))
        });
        if let Some((generation, limit, selection, title_revision)) = request {
            let current = move |app: &App| {
                app.with_state(|state| state.generation == generation && state.connected())
            };
            self.call::<agent_relay_desktop_core::contract::method::UploaderSessionsList>(
                LimitParams { limit: Some(limit) },
                move |app, result| {
                    if app.with_state(|state| state.generation) != generation {
                        return;
                    }
                    app.update_state(|state| {
                        state.refreshing_sessions = false;
                        if state.upload_selection_revision != selection
                            || state.title_write_revision != title_revision
                        {
                            state.uploader_stale = true;
                            state.stale_sessions = true;
                        }
                    });
                    if current(app)
                        && app.with_state(|state| {
                            state.upload_selection_revision == selection
                                && state.title_write_revision == title_revision
                        })
                    {
                        match result {
                            Err(error) => app.refresh_failed(&error),
                            Ok(listed) => {
                                app.update_state(|state| {
                                    let keys: std::collections::BTreeSet<String> =
                                        listed.sessions.iter().map(session_key).collect();
                                    state.session_selection.retain(|key| keys.contains(key));
                                    state.sessions = listed.sessions;
                                    state.sessions_refreshed = Some(crate::ui::now_ms());
                                });
                                app.reconcile_hidden_sessions();
                                // A title renamed here settles once the
                                // list shows it, whichever page is shown.
                                app.reconcile_native_session_titles();
                                app.update_uploader_views();
                            }
                        }
                    }
                    app.refresh_if_stale();
                },
            );
        }
    }

    /// The query itself changed: its pages start over from the first.
    pub(in crate::ui) fn session_query_changed(&self) {
        self.update_state(|state| state.session_query.forget_older_pages());
        self.session_first_page_changed();
        if let Some(shell) = self.shell() {
            shell.agent_chats.draw_from_the_start();
        }
    }

    /// What the rows show changed, not which rows the query asks for: the
    /// first page is read again and the older pages below it are kept.
    pub(in crate::ui) fn session_first_page_changed(&self) {
        self.update_state(|state| {
            state.session_query.revision += 1;
            state.session_query.known_revision = None;
            state.session_query.verification_pending = false;
            state.session_query.cursor = None;
            if state.session_query.older_pages == 0 {
                state.session_query.forget_older_pages();
            }
            state.stale_sessions = true;
        });
    }

    pub(in crate::ui) fn refresh_presentation_query(&self) {
        if !self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME)
        {
            return;
        }
        let changed = self.update_state(|state| {
            use std::hash::{Hash, Hasher};
            let mut wanted = state.wanted.iter().collect::<Vec<_>>();
            wanted.sort_by_key(|(key, _)| *key);
            let mut busy = state.busy_targets.iter().collect::<Vec<_>>();
            busy.sort();
            let mut idle = state
                .roster
                .iter()
                .filter(|a| a.liveness == agent_relay_node::relay::people::Liveness::Idle)
                .map(|a| &a.name)
                .collect::<Vec<_>>();
            idle.sort();
            let mut archived = state
                .archived_agents
                .iter()
                .map(|a| a.target.key())
                .collect::<Vec<_>>();
            archived.sort();
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            // A Devin Cloud session's activity changes by time alone; the
            // core's page must be read again when one does.
            let now = chrono::Utc::now().timestamp_millis();
            crate::models::activity_revision(&state.local_sessions, now).hash(&mut hash);
            (
                wanted,
                busy,
                &state.requesting,
                &state.stopping,
                idle,
                archived,
                state
                    .local_sessions
                    .iter()
                    .map(|s| {
                        (
                            s.upload_key().unwrap_or_else(|| s.target.key()),
                            (
                                &s.title,
                                s.live,
                                s.running,
                                &s.directory,
                                &s.project,
                                &s.host,
                                s.registration
                                    .as_ref()
                                    .map(|r| (&r.name, &r.alias, &r.address)),
                                state.presence_of(s).is_on(),
                            ),
                        )
                    })
                    .collect::<std::collections::BTreeMap<_, _>>(),
            )
                .hash(&mut hash);
            let version = hash.finish();
            let changed = state
                .session_query
                .presentation_revision
                .is_some_and(|old| old != version);
            state.session_query.presentation_revision = Some(version);
            changed
        });
        if changed {
            // Preserve a first page in flight; refresh_session_query coalesces
            // one follow-up read. Completed pages read the first again.
            if self.with_state(|state| state.session_query.local_sessions.is_some()) {
                self.session_first_page_changed();
            }
            self.refresh_upload_sessions();
        }
    }

    fn global_session_sort(&self) -> crate::models::LocalSessionSort {
        let Some(shell) = self.shell() else {
            return Default::default();
        };
        let page = &shell.pages.sessions;
        let sort = page.sort.get();
        if sort.column == crate::models::LocalSessionSortColumn::Reasoning {
            let supported = Default::default();
            page.sort.set(supported);
            supported
        } else {
            sort
        }
    }
    fn refresh_session_query(&self) {
        use agent_relay_desktop_core::contract::account::SessionQueryParams;
        let sort = self.global_session_sort();
        let hidden = if self.show_hidden_sessions() {
            vec![]
        } else {
            self.hidden_sessions().into_iter().collect()
        };
        let request = self.update_state(|state| {
            if state.busy || state.refreshing_sessions {
                state.stale_sessions = true;
                return None;
            }
            state.stale_sessions = false;
            state.refreshing_sessions = true;
            Some((
                state.generation,
                state.session_query.revision,
                state.upload_selection_revision,
                state.title_write_revision,
                SessionQueryParams {
                    presentation: Some(
                        agent_relay_desktop_core::contract::account::SessionQueryPresentation {
                            idle_names: state
                                .roster
                                .iter()
                                .filter(|a| {
                                    a.liveness == agent_relay_node::relay::people::Liveness::Idle
                                })
                                .map(|a| a.name.clone())
                                .collect(),
                            relay_states: state
                                .local_sessions
                                .iter()
                                .map(|s| {
                                    (
                                        s.upload_key().unwrap_or_else(|| s.target.key()),
                                        state.presence_of(s).is_on(),
                                    )
                                })
                                .collect(),
                            upload_states: state
                                .requesting
                                .union(&state.stopping)
                                .map(|key| (key.clone(), !state.stopping.contains(key)))
                                .collect(),
                            preparing: state.requesting.iter().cloned().collect(),
                        },
                    ),
                    query: state.session_search.clone(),
                    sort: if sort.column == crate::models::LocalSessionSortColumn::Reasoning {
                        "updated"
                    } else {
                        sort.column.query_name()
                    }
                    .into(),
                    ascending: sort.ascending,
                    // An older page is read once, below the pages kept;
                    // the first is read again after every change, so only
                    // it sends the revision.
                    cursor: state.session_query.cursor.clone(),
                    known_revision: state
                        .session_query
                        .known_revision
                        .filter(|_| state.session_query.cursor.is_none()),
                    limit: Some(200),
                    hidden,
                },
            ))
        });
        let Some((generation, query_revision, selection, title, request)) = request else {
            return;
        };
        let older = request.cursor.is_some();
        self.call::<agent_relay_desktop_core::contract::method::UploaderSessionsQuery>(
            request,
            move |app, result| {
                if app.with_state(|state| state.generation) != generation {
                    return;
                }
                let current = app.update_state(|state| {
                    state.refreshing_sessions = false;
                    let current = state.connected()
                        && state.session_query.revision == query_revision
                        && state.upload_selection_revision == selection
                        && state.title_write_revision == title;
                    if !current {
                        state.stale_sessions = true;
                    }
                    current
                });
                if current {
                    app.session_query_answered(result, older);
                }
                app.refresh_if_stale();
            },
        );
    }

    /// Handles the core's answer to a current session query read.
    fn session_query_answered(
        &self,
        result: Result<
            agent_relay_desktop_core::contract::account::SessionQueryPage,
            crate::bridge::CoreError,
        >,
        older: bool,
    ) {
        match result {
            Ok(page) => {
                self.accept_session_query_page(page, older);
                self.reconcile_hidden_sessions();
                self.refresh_session_facets();
                self.update_uploader_views();
            }
            // The pages' snapshot is gone: start over from the first.
            Err(error)
                if error.kind() == Some(ErrorKind::Busy)
                    && self.with_state(|state| state.session_query.cursor.is_some()) =>
            {
                self.session_query_changed();
            }
            Err(error) => {
                // A failed older page is not asked for again until the
                // first page has been read.
                if older {
                    self.update_state(|state| {
                        state.session_query.cursor = None;
                        state.session_query.older_page_waiting = true;
                    });
                }
                self.refresh_failed(&error)
            }
        }
    }

    /// Keeps a page the core answered: the first page, or an `older` one
    /// read from the cursor the pages kept ended on.
    fn accept_session_query_page(
        &self,
        page: agent_relay_desktop_core::contract::account::SessionQueryPage,
        older: bool,
    ) {
        use crate::models::SessionQueryPages;
        self.update_state(|state| {
            if !older {
                state.session_query.known_revision = if page.verification_pending {
                    None
                } else {
                    Some(page.revision)
                };
                state.session_query.verification_pending = page.verification_pending;
                state.session_query.older_page_waiting = false;
            }
            if !page.unchanged {
                let read = SessionQueryPages {
                    sessions: page.sessions,
                    local_sessions: page.local_sessions,
                    archived_keys: page.archived_keys.map(|keys| keys.into_iter().collect()),
                };
                // Older pages stay below the first; every row is sorted and
                // searched again here, so a row both hold shows once.
                let pages = if older || state.session_query.older_pages > 0 {
                    let kept = SessionQueryPages {
                        sessions: std::mem::take(&mut state.sessions),
                        local_sessions: state
                            .session_query
                            .local_sessions
                            .take()
                            .unwrap_or_default(),
                        archived_keys: state.session_query.archived_keys.take(),
                    };
                    if older {
                        state.session_query.cursor = None;
                        state.session_query.older_page_waiting = page.verification_pending
                            && read.sessions.is_empty()
                            && read.local_sessions.is_empty();
                        state.session_query.older_pages += 1;
                        state.session_query.next_cursor = page.next_cursor;
                        kept.extended(read)
                    } else {
                        kept.refreshed(read)
                    }
                } else {
                    state.session_query.next_cursor = page.next_cursor;
                    read
                };
                let keys = pages.keys();
                state.session_selection.retain(|key| keys.contains(key));
                state.sessions = pages.sessions;
                state.session_query.archived_keys = pages.archived_keys;
                state.session_query.local_sessions = Some(pages.local_sessions);
            }
            state.sessions_refreshed = Some(crate::ui::now_ms());
            state.session_error = None;
        });
    }

    pub(in crate::ui) fn finish_upload(&self, key: &str) {
        self.update_state(|state| {
            state.busy_uploads.remove(key);
            state.requesting.remove(key);
            state.stopping.remove(key);
        });
        self.refresh_presentation_query();
        self.render_sessions();
        self.refresh_uploader(true);
    }

    pub fn set_session_search(&self, value: &str) {
        let changed = self.update_state(|state| {
            let changed = state.session_search != value;
            state.session_search = value.to_string();
            changed
        });
        if changed {
            self.session_query_changed();
            if let Some(shell) = self.shell() {
                if let Some((search, Page::Sessions)) = shell.topbar_search.borrow().as_ref() {
                    if search.text().as_str() != value {
                        shell.pages.sessions.syncing_search.set(true);
                        search.set_text(value);
                        shell.pages.sessions.syncing_search.set(false);
                    }
                }
                // Commit query, chips and checks before doing any session-table work.
                self.render_session_controls(&shell.pages.sessions);
                shell.pages.sessions.schedule_search_results(self);
            }
        }
    }
}
