//! An agent elsewhere's uploaded session in its conversation: followed
//! through the core (`sessions.cloud_transcript.follow`), which answers as
//! soon as the session changes, and drawn with your direct messages.

use super::*;
use crate::bridge::{CoreError, Failure};
use crate::models::{chat_uploaded_failed, ChatActivity, ChatUploaded, CHAT_UPLOADED_EARLIER};
use agent_relay_desktop_core::contract::cloud_transcript::{
    CloudTranscriptFollowParams, CloudTranscriptUpdate,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_node::relay::protocol::ErrorKind;
use std::time::Instant;

/// The wait after an answer before asking again: a busy session is drawn a
/// few times a second, not once per event.
const PAUSE: Duration = Duration::from_millis(100);
/// The wait after a failed read.
const RETRY: Duration = Duration::from_secs(10);

pub(super) struct Uploaded {
    session_id: String,
    session: ChatUploaded,
    /// Your direct messages with the agent, once read.
    direct: Option<Vec<LocalTranscriptEntry>>,
    revision: Option<String>,
    /// The read in flight, by the connection it started in: a reconnect
    /// drops its answer.
    reading: Option<u64>,
    retry_at: Option<Instant>,
    error: Option<String>,
}

impl Uploaded {
    pub(super) fn new(session_id: String) -> Uploaded {
        Uploaded {
            session_id,
            session: ChatUploaded::default(),
            direct: None,
            revision: None,
            reading: None,
            retry_at: None,
            error: None,
        }
    }

    fn take(&mut self, answer: Result<CloudTranscriptUpdate, CoreError>) {
        self.reading = None;
        match answer {
            Ok(update) => {
                self.error = None;
                self.revision = Some(update.revision);
                if let Some(page) = update.page {
                    self.session
                        .replace(page.entries, page.next_cursor.is_some());
                }
            }
            Err(error) => {
                // Cloud no longer shows it to you: neither does this.
                if matches!(
                    error.failure,
                    Failure::Core(
                        ErrorKind::CloudRefused | ErrorKind::NotSignedIn | ErrorKind::NotFound
                    )
                ) {
                    self.session.clear();
                }
                self.error = Some(error.message);
                self.retry_at = Some(Instant::now() + RETRY);
            }
        }
    }
}

impl Thread {
    /// Whether the conversation shown includes an uploaded session.
    pub(super) fn shows_uploaded(&self) -> bool {
        self.uploaded.borrow().is_some()
    }

    /// Takes a read of your direct messages; returns whether one of yours
    /// is new since the last read.
    pub(super) fn take_direct(&self, read: Vec<LocalTranscriptEntry>) -> bool {
        let mut uploaded = self.uploaded.borrow_mut();
        let Some(uploaded) = uploaded.as_mut() else {
            return false;
        };
        let Some(held) = uploaded.direct.as_mut() else {
            uploaded.direct = Some(read);
            return false;
        };
        let known: HashSet<String> = held.iter().map(|entry| entry.id.clone()).collect();
        let sent = read
            .iter()
            .any(|entry| entry.role == "user" && !known.contains(&entry.id));
        // A read is the newest messages: older ones read before stay.
        let read_ids: HashSet<&str> = read.iter().map(|entry| entry.id.as_str()).collect();
        held.retain(|entry| !read_ids.contains(entry.id.as_str()));
        held.extend(read);
        sent
    }

    /// Draws the session with your direct messages; returns whether a
    /// message waiting at the end has arrived.
    pub(super) fn show_uploaded(&self, agent: &ChatAgent, person: &str, sent: bool) -> bool {
        let (entries, caption, error, loading) = {
            let uploaded = self.uploaded.borrow();
            let Some(uploaded) = uploaded.as_ref() else {
                return false;
            };
            let direct = uploaded.direct.as_deref().unwrap_or_default();
            (
                uploaded.session.with_direct(direct),
                uploaded.session.earlier,
                uploaded.error.as_deref().map(chat_uploaded_failed),
                uploaded.direct.is_none()
                    || (uploaded.revision.is_none() && uploaded.error.is_none()),
            )
        };
        self.uploaded_earlier.set_visible(caption);
        self.uploaded_error
            .set_text(error.as_deref().unwrap_or_default());
        self.uploaded_error.set_visible(error.is_some());
        let waiting = self.pending.first_child().is_some();
        let arrived = self.show(entries, &entry_source(agent), person);
        if matches!(agent.activity, ChatActivity::Offline | ChatActivity::Ended) {
            // Its session stopped where it was, mid-turn or not.
            self.working.set_visible(false);
        }
        if sent {
            self.clear_pending();
        }
        if loading && self.ids.borrow().is_empty() {
            self.placeholder.set_text(CHAT_LOADING);
        }
        arrived || (waiting && sent)
    }

    /// Draws `entries` as the whole conversation: only what is new when the
    /// rest is drawn already.
    fn show(&self, entries: Vec<LocalTranscriptEntry>, source: &str, person: &str) -> bool {
        let known = self.kept.borrow().len();
        if known > 0 && entries.starts_with(&self.kept.borrow()) {
            return known < entries.len() && self.append(entries[known..].to_vec(), source, person);
        }
        let before = std::mem::take(&mut *self.kept.borrow_mut())
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        let count = earlier::SHOWN.max(self.showing.get());
        self.clear_drawn();
        self.draw_newest(entries, count, source, person, &before)
    }

    /// Whether the person's turn `entry` can be the message waiting at the
    /// end. An uploaded session has turns others sent or typed there too.
    pub(super) fn awaits(&self, entry: &LocalTranscriptEntry) -> bool {
        !self.is_uploaded(entry)
            || self
                .awaited
                .borrow()
                .iter()
                .any(|sent| sent == entry.text.trim())
    }

    /// Whether `entry` was written on another computer: nothing in it may
    /// name a file to open on this one.
    pub(super) fn is_uploaded(&self, entry: &LocalTranscriptEntry) -> bool {
        self.elsewhere.get() && !entry.id.starts_with(CHAT_DIRECT)
    }

    /// The saved images `body` names and what is left of it; an uploaded
    /// session's stay text.
    pub(super) fn attached(
        &self,
        entry: &LocalTranscriptEntry,
        body: String,
    ) -> (String, Vec<String>) {
        if self.is_uploaded(entry) {
            (body, Vec::new())
        } else {
            chat_attached_images(&body, &attachments_dir())
        }
    }

    /// The next read of the session, when none is in flight.
    fn next_uploaded_read(&self, connection: u64) -> Option<(CloudTranscriptFollowParams, u64)> {
        let mut uploaded = self.uploaded.borrow_mut();
        let uploaded = uploaded.as_mut()?;
        if uploaded.reading == Some(connection)
            || uploaded.retry_at.is_some_and(|at| Instant::now() < at)
        {
            return None;
        }
        uploaded.reading = Some(connection);
        uploaded.retry_at = None;
        Some((
            CloudTranscriptFollowParams {
                session_id: uploaded.session_id.clone(),
                source: None,
                after: uploaded.revision.clone(),
            },
            self.generation.get(),
        ))
    }
}

impl App {
    /// The uploaded session shown for `agent`, when this core can follow it.
    pub(super) fn uploaded_session(&self, agent: &ChatAgent) -> Option<String> {
        let session = agent.uploaded_session()?;
        self.bridge()
            .offers(desktop_method::SessionsCloudTranscriptFollow::NAME)
            .then(|| session.to_string())
    }

    /// Whether `agent`, the one shown, runs another session than the one
    /// its conversation was opened with.
    pub(super) fn uploaded_session_changed(&self, agent: &ChatAgent) -> bool {
        self.uploaded_session(agent).is_some_and(|session| {
            self.with_chat(|page| {
                let uploaded = page.thread.uploaded.borrow();
                uploaded.as_ref().map(|shown| shown.session_id.as_str()) != Some(&session)
            }) == Some(true)
        })
    }

    /// Asks the core for the session's next change, and again after each
    /// answer while the page is shown. The follow timer starts it again
    /// after an error, a reconnect or a while out of sight.
    pub(super) fn follow_uploaded(&self) {
        if self.page() != crate::ui::state::Page::Chat || !self.window().is_visible() {
            return;
        }
        let connection = self.with_state(|state| state.generation);
        let Some((params, generation)) = self
            .with_chat(|page| page.thread.next_uploaded_read(connection))
            .flatten()
        else {
            return;
        };
        self.view_call::<desktop_method::SessionsCloudTranscriptFollow>(
            params,
            move |app, answer| {
                let person = app.person_name();
                let agent = app
                    .with_chat(|page| page.selected.borrow().clone())
                    .flatten()
                    .and_then(|key| app.chat_agent(&key));
                app.with_chat(|chat| {
                    let thread = &chat.thread;
                    if thread.generation.get() != generation {
                        return;
                    }
                    if let Some(uploaded) = thread.uploaded.borrow_mut().as_mut() {
                        uploaded.take(answer);
                    }
                    // Gone from the roster for a moment: the next answer or
                    // read of your messages draws it.
                    let Some(agent) = &agent else {
                        return;
                    };
                    if thread.show_uploaded(agent, &person, false) {
                        thread.set_status(Some(CHAT_DELIVERED.to_string()));
                        chat.composer.note.set_text(CHAT_DELIVERED);
                    }
                });
                let weak = app.downgrade();
                glib::timeout_add_local_once(PAUSE, move || {
                    if let Some(app) = weak.upgrade() {
                        app.follow_uploaded();
                    }
                });
            },
        );
    }
}

/// The caption over a long session, and the note under the conversation when
/// the session cannot be read.
pub(super) fn notes() -> (gtk::Label, gtk::Label) {
    let earlier = text(CHAT_UPLOADED_EARLIER, &["secondary", "caption"]).centered();
    earlier.set_halign(gtk::Align::Center);
    let error = text("", &["secondary", "caption"]).wrapped();
    for note in [&earlier, &error] {
        note.set_visible(false);
    }
    (earlier, error)
}
