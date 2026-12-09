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
        let Some(shell) = self.shell() else {
            return;
        };
        let scroller = &shell.agent_chats.scroller;
        if self.page() != crate::ui::state::Page::Sessions
            || !scroller.is_mapped()
            || !shell.agent_chats.shows_chats()
        {
            return;
        }
        let adjustment = scroller.vadjustment();
        if adjustment.page_size() <= 0.0
            || !shell.agent_chats.laid_out()
            || adjustment.value() + adjustment.page_size() + 200.0 < adjustment.upper()
        {
            return;
        }
        if shell.agent_chats.draw_more() {
            self.render_agent_chats();
            return;
        }
        if !shell.agent_chats.reads_older_history() {
            return;
        }
        let paged = self
            .bridge()
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME);
        let load = self.update_state(|state| {
            if !state.connected()
                || state.busy
                || state.refreshing_sessions
                || state.sessions_refreshed.is_none()
                || state.account().phase.as_deref() == Some("preparing_local_sessions")
            {
                return false;
            }
            if paged {
                let query = &mut state.session_query;
                if query.next_cursor.is_none() || query.older_page_waiting || query.cursor.is_some() {
                    return false;
                }
                query.cursor = query.next_cursor.clone();
                return true;
            }
            if state.session_query.limit >= 10_000
                || state.sessions.len() < state.session_query.limit
            {
                return false;
            }
            state.session_query.limit = (state.session_query.limit + 500).min(10_000);
            true
        });
        if load {
            self.refresh_uploader(true);
        }
    }

    /// Checks for more history whenever the list scrolls or changes size.
    pub(in crate::ui) fn connect_session_pagination(&self, adjustment: &gtk::Adjustment) {
        let weak = self.downgrade();
        adjustment.connect_value_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.load_more_sessions_if_needed();
            }
        });
        let weak = self.downgrade();
        adjustment.connect_changed(move |_| {
            if let Some(app) = weak.upgrade() {
                app.load_more_sessions_if_needed();
            }
        });
    }

    pub(super) fn restore_default_query_view(&self, page: &SessionsPage) {
        if !self.with_state(|state| state.restored_default_session_view) {
            if let Some(view) = self.saved_session_views().default_view() {
                let config = &view.configuration;
                page.grouping.set(config.grouping.min(6));
                page.sort.set(
                    if self.bridge().offers(agent_relay_desktop_core::contract::method::UploaderSessionsQuery::NAME)
                        && config.sort.column == crate::models::LocalSessionSortColumn::Reasoning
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
