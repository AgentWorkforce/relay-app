//! Which agents Chat lists: every session on this machine, and someone
//! else's agent when it is searched for, shown or has written to you.

use crate::models::{chat_agents, chat_elsewhere_agents, merge_local_sessions, ChatAgent};
use crate::ui::app::App;

impl App {
    pub(in crate::ui) fn chat_agents(&self) -> Vec<ChatAgent> {
        self.chat_agents_with_unlisted(false)
    }

    /// Links can open an agent before search, unread state, or selection
    /// makes it visible in the sidebar.
    pub(in crate::ui) fn chat_agents_with_unlisted(&self, include_unlisted: bool) -> Vec<ChatAgent> {
        // Someone else's agent is listed when the search finds it, while
        // it is the one shown, and whenever it sent you a message you have
        // not opened.
        let (query, shown) = self
            .with_chat(|page| (page.filters.read().query, page.selected.borrow().clone()))
            .unwrap_or_default();
        // Workspace agents have no special assistant admission. In
        // particular, the workspace's Skip is never a local-provider fallback.
        let others = |agent: &ChatAgent| {
            include_unlisted
                || (!query.trim().is_empty() && agent.matches(&query))
                || shown.as_deref() == Some(agent.key().as_str())
                || self.chat_unread(&agent.relay_names()) > 0
        };
        self.with_state(|state| {
            // Every session here, whatever the sessions list's search shows
            // (Chat has its own search); sessions that search found beyond
            // them are kept, so one opened from its results is listed.
            let mut local = state.local_sessions.clone();
            for found in state.session_query.local_sessions.iter().flatten() {
                if !local.iter().any(|s| s.target.key() == found.target.key()) {
                    local.push(found.clone());
                }
            }
            let rows = merge_local_sessions(&state.sessions, &local);
            let now_ms = chrono::Utc::now().timestamp_millis();
            chat_agents(
                &rows,
                |session| {
                    let name = session.registration.as_ref()?.name.clone();
                    state
                        .local_agents
                        .iter()
                        .find(|agent| agent.name == name)
                        .and_then(|agent| agent.spawn.as_ref())
                        .map(|spawn| spawn.work.state.clone())
                },
                |row| {
                    state.title_overviews.get(&row.key()).map(|overview| {
                        if overview.description.trim().is_empty() {
                            overview.title.clone()
                        } else {
                            overview.description.clone()
                        }
                    })
                },
                now_ms,
            )
            .into_iter()
            .chain(chat_elsewhere_agents(&state.roster, &rows, now_ms, &others))
            .collect()
        })
    }

    pub(in crate::ui) fn chat_agent(&self, key: &str) -> Option<ChatAgent> {
        self.chat_agents()
            .into_iter()
            .find(|agent| agent.key() == key)
    }
}
