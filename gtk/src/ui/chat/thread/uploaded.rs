//! An explicit uploaded-copy reader; healthy local reading stays the default.
use super::*;
use crate::models::{
    uploaded_chat_id, UploadedChatPages, UPLOADED_CHAT_ACTION, UPLOADED_CHAT_DETAIL,
    UPLOADED_CHAT_EMPTY, UPLOADED_CHAT_LOCAL_ACTION, UPLOADED_CHAT_SCOPE_CHANGED,
    UPLOADED_CHAT_TITLE,
};
use agent_relay_desktop_core::contract::{cloud_transcript::CloudTranscriptParams, method};
use agent_relay_node::relay::state::SignInState;

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    connection: u64,
    identity: u64,
    site: String,
    person: String,
    workspace: String,
}

pub(super) struct Reader {
    pub(super) active: Cell<bool>,
    eligible: Cell<bool>,
    note: gtk::Label,
    action: gtk::Button,
    bound: RefCell<Option<Scope>>,
    expired: Cell<bool>,
    connection: RefCell<Option<glib::SignalHandlerId>>,
}

impl Reader {
    pub(super) fn build(column: &gtk::Box) -> Self {
        let note = text("", &["secondary"]).wrapped();
        note.set_visible(false);
        column.append(&note);
        let action = gtk::Button::with_label(UPLOADED_CHAT_ACTION);
        action.set_halign(gtk::Align::Start);
        widgets::action_cursor(&action);
        action.set_visible(false);
        column.append(&action);
        Self {
            active: Cell::new(false),
            eligible: Cell::new(false),
            note,
            action,
            bound: RefCell::default(),
            expired: Cell::new(false),
            connection: RefCell::default(),
        }
    }

    /// Refresh keeps the bound scope; choosing a different row starts anew.
    pub(super) fn reset(&self, previous: &str, next: &str) -> bool {
        if let Some(connection) = self.connection.borrow_mut().take() {
            self.action.disconnect(connection);
        }
        let was_uploaded = self.active.replace(false);
        self.eligible.set(false);
        self.note.set_visible(false);
        self.action.set_visible(false);
        self.action.set_sensitive(true);
        self.action.set_label(UPLOADED_CHAT_ACTION);
        if previous != next {
            self.bound.borrow_mut().take();
            self.expired.set(false);
        }
        was_uploaded
    }
}

fn row(agent: &ChatAgent) -> Option<&crate::models::LocalSessionRow> {
    match &agent.place {
        ChatPlace::Local { row, .. } | ChatPlace::History(row) => Some(row),
        ChatPlace::Elsewhere(_) => None,
    }
}

impl App {
    fn uploaded_scope(&self) -> Option<Scope> {
        self.with_state(|state| {
            let account = state.account();
            if !state.core_connected
                || account.state != SignInState::SignedIn
                || account.needs_sign_in
            {
                return None;
            }
            Some(Scope {
                connection: state.generation,
                identity: state.request_identity_revision,
                site: account.site_url?,
                person: account.person?.id?,
                workspace: account.workspace_id?,
            })
        })
    }

    /// Bind only local metadata. Opening a chat never requests its uploaded copy.
    pub(super) fn prepare_uploaded_chat(&self, agent: &ChatAgent, generation: u64) {
        if row(agent).and_then(uploaded_chat_id).is_none() {
            return;
        }
        let scope = self.uploaded_scope();
        let weak = self.downgrade();
        let agent = agent.clone();
        self.with_chat(|chat| {
            let reader = &chat.thread.uploaded;
            reader.eligible.set(true);
            if !reader.expired.get() {
                let mut bound = reader.bound.borrow_mut();
                match (bound.as_ref(), scope.as_ref()) {
                    (Some(previous), Some(current)) if previous == current => {}
                    (None, Some(current)) => *bound = Some(current.clone()),
                    _ => reader.expired.set(true),
                }
            }
            let connection = reader.action.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                if app.with_chat(|chat| chat.thread.generation.get()) != Some(generation) {
                    return;
                }
                if app.with_chat(|chat| chat.thread.uploaded.active.get()) == Some(true) {
                    app.load_chat_thread(&agent.key());
                } else {
                    app.choose_uploaded_chat(&agent);
                }
            });
            *reader.connection.borrow_mut() = Some(connection);
        });
    }

    pub(super) fn offer_uploaded_chat(&self, generation: u64) {
        self.with_chat(|chat| {
            let reader = &chat.thread.uploaded;
            if chat.thread.generation.get() == generation
                && reader.eligible.get()
                && !reader.active.get()
            {
                reader.action.set_visible(true);
                reader.action.set_sensitive(true);
            }
        });
    }

    fn choose_uploaded_chat(&self, agent: &ChatAgent) {
        let Some(id) = row(agent).and_then(uploaded_chat_id).map(str::to_owned) else {
            return;
        };
        let Some(generation) = self.with_chat(|chat| chat.thread.reset(agent)) else {
            return;
        };
        self.prepare_uploaded_chat(agent, generation);
        self.with_chat(|chat| {
            let reader = &chat.thread.uploaded;
            reader.active.set(true);
            reader
                .note
                .set_text(&format!("{UPLOADED_CHAT_TITLE}\n{UPLOADED_CHAT_DETAIL}"));
            reader.note.set_visible(true);
            reader.action.set_label(UPLOADED_CHAT_LOCAL_ACTION);
            reader.action.set_visible(true);
            reader.action.set_sensitive(false);
            chat.thread
                .placeholder
                .set_text("Reading uploaded transcript…");
        });
        let scope = self.uploaded_scope();
        if let Some(scope) = scope.filter(|scope| self.current_uploaded(generation, scope)) {
            self.read_uploaded_chat(id, scope, generation, UploadedChatPages::default());
        } else {
            self.uploaded_error(generation, UPLOADED_CHAT_SCOPE_CHANGED);
        }
    }

    // A numeric thread generation can recur after an account switch replaces
    // the shell. A callback may affect only the reader with its original scope.
    fn owns_uploaded(&self, generation: u64, scope: &Scope) -> bool {
        self.with_chat(|chat| {
            let reader = &chat.thread.uploaded;
            chat.thread.generation.get() == generation
                && reader.active.get()
                && reader.bound.borrow().as_ref() == Some(scope)
        }) == Some(true)
    }

    fn current_uploaded(&self, generation: u64, scope: &Scope) -> bool {
        self.owns_uploaded(generation, scope)
            && self.with_chat(|chat| !chat.thread.uploaded.expired.get()) == Some(true)
            && self.uploaded_scope().as_ref() == Some(scope)
    }

    /// The existing follow tick checks scope only; it never polls this copy.
    pub(super) fn uploaded_scope_changed(&self) -> bool {
        let scope = self.uploaded_scope();
        let Some((generation, changed)) = self.with_chat(|chat| {
            let reader = &chat.thread.uploaded;
            (
                chat.thread.generation.get(),
                reader.active.get() && (reader.expired.get() || *reader.bound.borrow() != scope),
            )
        }) else {
            return false;
        };
        if changed {
            self.uploaded_error(generation, UPLOADED_CHAT_SCOPE_CHANGED);
        }
        changed
    }

    fn read_uploaded_chat(
        &self,
        id: String,
        scope: Scope,
        generation: u64,
        mut pages: UploadedChatPages,
    ) {
        if !self.owns_uploaded(generation, &scope) {
            return;
        }
        if !self.current_uploaded(generation, &scope) {
            self.uploaded_error(generation, UPLOADED_CHAT_SCOPE_CHANGED);
            return;
        }
        let params = CloudTranscriptParams {
            session_id: id.clone(),
            source: Some("claude".into()),
            cursor: pages.cursor.clone(),
            limit: Some(200),
        };
        self.call::<method::SessionsCloudTranscript>(params, move |app, result| {
            if !app.owns_uploaded(generation, &scope) {
                return;
            }
            if !app.current_uploaded(generation, &scope) {
                app.uploaded_error(generation, UPLOADED_CHAT_SCOPE_CHANGED);
                return;
            }
            let page = match result {
                Ok(page) => page,
                Err(error) => {
                    app.uploaded_error(generation, &error.message);
                    return;
                }
            };
            if let Err(error) = pages.append(page) {
                app.uploaded_error(generation, error);
                return;
            }
            let person = app.person_name();
            app.with_chat(|chat| {
                let thread = &chat.thread;
                let first = thread.kept.borrow().is_empty();
                thread.clear_drawn();
                thread.loading.borrow_mut().clear();
                thread.table_cells.set(4000);
                thread.take_page(pages.entries.clone());
                thread.finish_loading("claude", &person);
                if first {
                    thread.scroll_to_latest();
                }
            });
            if pages.complete {
                app.chat_read_ended();
                app.with_chat(|chat| chat.thread.uploaded.action.set_sensitive(true));
                if pages.entries.is_empty() {
                    app.uploaded_error(generation, UPLOADED_CHAT_EMPTY);
                }
            } else {
                app.read_uploaded_chat(id, scope, generation, pages);
            }
        });
    }

    fn uploaded_error(&self, generation: u64, error: &str) {
        self.chat_read_ended();
        self.with_chat(|chat| {
            if chat.thread.generation.get() != generation {
                return;
            }
            let reader = &chat.thread.uploaded;
            if error == UPLOADED_CHAT_SCOPE_CHANGED {
                reader.expired.set(true);
                chat.thread.clear_drawn();
                chat.thread.kept.borrow_mut().clear();
            }
            reader.note.set_text(&format!(
                "{UPLOADED_CHAT_TITLE}\n{UPLOADED_CHAT_DETAIL}\n{error}"
            ));
            reader.action.set_sensitive(true);
            chat.composer.note.set_text(error);
            if chat.thread.ids.borrow().is_empty() {
                chat.thread.placeholder.set_text(error);
                chat.thread.placeholder.set_visible(true);
            }
        });
    }
}
