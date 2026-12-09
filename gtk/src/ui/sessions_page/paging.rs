//! Reaching older sessions from the agent chats: scrolling near the end of
//! the list draws the next chats read, then reads the core's next query page
//! (a longer list from a core that does not page), and a saved default view
//! is applied once on the first open.
use super::*;

impl App {
    /// When the agent chats are scrolled near their end: draws the next
    /// chats already read, or under All reads older history. That is the
    /// core's next query page, kept below the pages already read, or a
    /// longer list from a core that does not page.
    pub(in crate::ui) fn load_more_sessions_if_needed(&self) {
        // The prototype uses explicit page controls; layout and scroll events
        // never drain the core's query pages in the background.
    }

    pub(in crate::ui) fn can_read_older_session_page(&self) -> bool {
        let paged = self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME);
        self.with_state(|state| {
            state.connected()
                && !state.busy
                && !state.refreshing_sessions
                && state.sessions_refreshed.is_some()
                && state.account().phase.as_deref() != Some("preparing_local_sessions")
                && if paged {
                    state.session_query.next_cursor.is_some()
                        && !state.session_query.older_page_waiting
                        && state.session_query.cursor.is_none()
                } else {
                    state.session_query.limit < 10_000
                        && state.sessions.len() >= state.session_query.limit
                }
        })
    }

    pub(in crate::ui) fn read_older_session_page(&self) {
        if !self.can_read_older_session_page() {
            return;
        }
        let paged = self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME);
        self.update_state(|state| {
            if paged {
                state.session_query.cursor = state.session_query.next_cursor.clone();
            } else {
                state.session_query.limit = (state.session_query.limit + 500).min(10_000);
            }
        });
        self.refresh_uploader(true);
    }

    pub(super) fn restore_default_query_view(&self, page: &SessionsPage) {
        if !self.with_state(|state| state.restored_default_session_view) {
            if let Some(view) = self.saved_session_views().default_view() {
                let config = &view.configuration;
                page.grouping.set(config.grouping.min(6));
                page.sort.set(
                    if self.bridge().offers(
                        agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME,
                    ) && config.sort.column == crate::models::LocalSessionSortColumn::Reasoning
                    {
                        LocalSessionSort::default()
                    } else {
                        config.sort
                    },
                );
                self.update_state(|state| state.session_search = config.search.clone());
                let _ = self
                    .inner
                    .prefs
                    .borrow_mut()
                    .set(crate::models::SESSION_COLUMNS_KEY, config.layout().value());
                let _ = self
                    .inner
                    .prefs
                    .borrow_mut()
                    .set("showHiddenSessions.v1", config.show_hidden.into());
            }
            self.update_state(|state| state.restored_default_session_view = true);
            self.session_query_changed();
        }
    }
}
