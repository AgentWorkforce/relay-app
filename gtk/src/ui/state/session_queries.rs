use agent_relay_node::relay::contract::agents::LocalSession;

#[derive(Default)]
pub struct SessionQueryState {
    pub limit: usize,
    pub cursor: Option<String>,
    pub next_cursor: Option<String>,
    /// How many older query pages are kept below the first, which is read
    /// again after every change.
    pub older_pages: usize,
    /// An older page that waits for upload verification added nothing; the
    /// next read of the first page lets the list ask again.
    pub older_page_waiting: bool,
    pub revision: u64,
    pub presentation_revision: Option<u64>,
    pub known_revision: Option<u64>,
    pub verification_pending: bool,
    pub facets: Option<std::rc::Rc<agent_relay_desktop_core::contract::account::SessionFacetsPage>>,
    pub facets_loading: bool,
    pub hidden_confirmed: std::collections::BTreeSet<String>,
    pub upload_policy_revision: Option<i64>,
    pub hidden_retry_scheduled: bool,
    pub hidden_retry_attempt: u32,
    /// Retired hides whose exclusion failed and hides still on the relay
    /// after theirs: a reconcile skips them until the backoff timer fires,
    /// the connection is replaced or the account signs in.
    pub hidden_retry_waiting: std::collections::BTreeSet<String>,
    /// Retired hides whose exclusion succeeded before a `sessions.list`
    /// answer said whether the chat is on the relay.
    pub hidden_excluded: std::collections::BTreeSet<String>,
    /// Whether a `sessions.list` answer was kept on this connection, so
    /// which chats are on the relay is known.
    pub registrations_read: bool,
    pub archived_keys: Option<std::collections::BTreeSet<String>>,
    pub local_sessions: Option<Vec<LocalSession>>,
}

impl SessionQueryState {
    /// The query's pages start over from the first.
    pub fn forget_older_pages(&mut self) {
        self.next_cursor = None;
        self.older_pages = 0;
        self.older_page_waiting = false;
    }
}

impl super::super::State {
    /// A retired hide kept while signed out has no retry timer; signing in
    /// lets the reads that follow send it again.
    pub(crate) fn release_hidden_waits_on_sign_in(
        &mut self,
        before: agent_relay_node::relay::state::SignInState,
        after: agent_relay_node::relay::state::SignInState,
    ) {
        use agent_relay_node::relay::state::SignInState::SignedIn;
        if after == SignedIn && before != SignedIn {
            self.session_query.hidden_retry_waiting.clear();
        }
    }

    pub(super) fn interrupt_session_queries(&mut self) {
        self.hiding_sessions.clear();
        self.session_query.facets_loading = false;
        self.session_query.hidden_confirmed.clear();
        self.session_query.upload_policy_revision = None;
        self.session_query.hidden_retry_scheduled = false;
        self.session_query.hidden_retry_attempt = 0;
        self.session_query.hidden_retry_waiting.clear();
        self.session_query.hidden_excluded.clear();
        self.session_query.registrations_read = false;
        self.session_query.presentation_revision = None;
        self.session_query.known_revision = None;
        self.session_query.cursor = None;
        self.session_query.forget_older_pages();
        self.session_query.verification_pending = false;
        self.session_query.revision = self.session_query.revision.wrapping_add(1);
    }
}
