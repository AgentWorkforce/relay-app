//! `sessions.cloud_transcript.follow`: the newest part of an uploaded
//! session, answered again as soon as it changes.
//!
//! While someone follows a session the core holds one live stream of it and
//! merges its frames into the newest page. Whenever there is no stream, the
//! page is read from `/events` every `POLL` instead. The order matters: a
//! stream opened without a cursor covers everything `/events` does not show
//! yet, so the page is read once the stream is open and frames go on top.

use super::frames::Frame;
use super::live::Refused;
use super::window::Window;
use super::CloudTranscriptPage;
use crate::contract::cloud_transcript::CloudTranscriptUpdate;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// How long a call waits for a change, below the apps' 30-second read limit.
const WAIT: Duration = Duration::from_secs(20);
/// How long a session is followed after the last call for it.
const IDLE: Duration = Duration::from_secs(30);
/// How often `/events` is read while there is no stream.
const POLL: Duration = Duration::from_secs(5);
/// How long until a deployment without live streams is asked again.
const UNSUPPORTED: Duration = Duration::from_secs(300);
const LONGEST_BACKOFF: Duration = Duration::from_secs(30);
/// A stream that ends sooner than this counts as a failure.
const BRIEF: Duration = Duration::from_secs(1);
/// A stream that lasts this long clears the failures before it.
const HEALTHY: Duration = Duration::from_secs(10);
/// Past this many times the page's size, the page is loaded afresh.
const GROWTH: usize = 4;

/// Where the follower reads from; Cloud, except in tests.
pub(super) trait Source: Send + Sync + 'static {
    /// The session's stored source, when the caller gave one.
    fn named(&self) -> Option<&str>;
    /// Whether the account that opened the session is still signed in.
    fn current(&self) -> bool;
    fn page(&self) -> BoxFuture<'_, Result<Value, RpcError>>;
    fn open<'a>(
        &'a self,
        source: &'a str,
        cursor: Option<&'a str>,
    ) -> BoxFuture<'a, Result<mpsc::Receiver<Frame>, Refused>>;
}

#[derive(Clone, Default)]
struct Update {
    /// 0 until the first read is answered.
    number: u64,
    page: Option<Arc<CloudTranscriptPage>>,
    error: Option<RpcError>,
    live: bool,
}

pub(super) struct Follower {
    /// Tells this follower's revisions from an earlier one's.
    id: u64,
    limit: usize,
    updates: watch::Sender<Update>,
    waiting: AtomicUsize,
    last_call: Mutex<Instant>,
}

/// One call in progress; the follower is kept while there is one.
pub(super) struct Call(Arc<Follower>);

impl Drop for Call {
    fn drop(&mut self) {
        *self.0.last_call.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        self.0.waiting.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Call {
    /// The transcript once it differs from `after`, or no page when nothing
    /// changed within `WAIT`.
    pub(super) async fn next(
        &self,
        after: Option<&str>,
    ) -> Result<CloudTranscriptUpdate, RpcError> {
        let mut updates = self.0.updates.subscribe();
        let changed = updates.wait_for(|update| {
            update.number > 0 && Some(self.0.revision(update).as_str()) != after
        });
        let changed = match tokio::time::timeout(WAIT, changed).await {
            Ok(Ok(update)) => Some(update.clone()),
            _ => None,
        };
        let Some(update) = changed else {
            return Ok(CloudTranscriptUpdate {
                revision: after.unwrap_or_default().to_string(),
                live: self.0.updates.borrow().live,
                page: None,
            });
        };
        if let Some(error) = update.error {
            return Err(error);
        }
        Ok(CloudTranscriptUpdate {
            revision: self.0.revision(&update),
            live: update.live,
            page: update.page.as_deref().cloned(),
        })
    }
}

/// How a stream ended.
#[derive(Debug, PartialEq)]
enum Ended {
    /// Cloud asks for a new connection from the cursor, now.
    Renew,
    /// Open again without the cursor.
    Resync,
    Lost,
    /// Cloud has not said which source the session is stored under yet.
    Unnamed,
    Refused(Refused),
    /// Nobody follows the session any more.
    Unwanted,
}

/// What the running follower holds between streams.
#[derive(Default)]
struct Held {
    window: Option<Window>,
    cursor: Option<String>,
    failures: u32,
}

impl Follower {
    pub(super) fn new(limit: usize) -> Arc<Follower> {
        static IDS: AtomicU64 = AtomicU64::new(1);
        Arc::new(Follower {
            // Also tells it from one before the core restarted.
            id: (std::process::id() as u64) << 32 | IDS.fetch_add(1, Ordering::Relaxed),
            limit,
            updates: watch::Sender::new(Update::default()),
            waiting: AtomicUsize::new(0),
            last_call: Mutex::new(Instant::now()),
        })
    }

    pub(super) fn call(self: &Arc<Follower>) -> Call {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        Call(self.clone())
    }

    pub(super) fn idle(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) == 0
            && self
                .last_call
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .elapsed()
                >= IDLE
    }

    fn revision(&self, update: &Update) -> String {
        format!("{:x}-{}", self.id, update.number)
    }

    /// Publishes the window, waking callers only when what they show changed.
    fn publish(&self, window: Option<&Window>, error: Option<RpcError>, live: bool) {
        let page = window.map(Window::page);
        self.updates.send_if_modified(|update| {
            let same = update.number > 0
                && update.live == live
                && update.page.as_deref() == page.as_ref()
                && update.error.is_none()
                && error.is_none();
            if !same {
                *update = Update {
                    number: update.number + 1,
                    page: page.map(Arc::new),
                    error,
                    live,
                };
            }
            !same
        });
    }

    fn unwanted(&self, source: &impl Source) -> bool {
        self.idle() || !source.current()
    }

    /// Follows the session until nobody asks for it or the account changes.
    pub(super) async fn run(&self, source: &impl Source) {
        let mut held = Held::default();
        self.load(source, &mut held, false).await;
        while !self.unwanted(source) {
            let started = Instant::now();
            let ended = self.stream(source, &mut held).await;
            let brief = started.elapsed() < BRIEF;
            if started.elapsed() >= HEALTHY {
                held.failures = 0;
            }
            let wait = match ended {
                Ended::Unwanted => return,
                Ended::Renew if !brief => {
                    held.failures = 0;
                    continue;
                }
                Ended::Resync if !brief && held.failures == 0 => {
                    held.failures = 1;
                    continue;
                }
                // The refused cursor is gone: ask once more without it.
                Ended::Refused(Refused {
                    status: Some(409),
                    retry_after: None,
                }) if held.cursor.take().is_some() => continue,
                Ended::Refused(Refused {
                    status: Some(501), ..
                }) => UNSUPPORTED,
                Ended::Unnamed => POLL,
                Ended::Refused(refused) => wait(held.failures, refused.retry_after),
                Ended::Renew | Ended::Resync | Ended::Lost => wait(held.failures, None),
            };
            held.failures = held.failures.saturating_add(1);
            self.poll(source, &mut held, wait).await;
        }
    }

    /// Reads `/events` now and every `POLL` until `wait` has passed.
    async fn poll(&self, source: &impl Source, held: &mut Held, wait: Duration) {
        let until = Instant::now() + wait;
        loop {
            self.load(source, held, false).await;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || self.unwanted(source) {
                return;
            }
            tokio::time::sleep(left.min(POLL)).await;
            if Instant::now() >= until {
                return;
            }
        }
    }

    /// Replaces the window with the newest page. The next stream then opens
    /// without a cursor: the page may lack what the cursor is already past.
    /// A page that cannot be read now leaves the last one shown; one that is
    /// refused (signed out, erased, no access) clears it. True when loaded.
    async fn load(&self, source: &impl Source, held: &mut Held, live: bool) -> bool {
        let loaded = match source.page().await {
            Ok(response) => Window::load(&response),
            Err(error) => Err(error),
        };
        if !source.current() {
            return false;
        }
        match loaded {
            Ok(window) => {
                held.cursor = None;
                held.window = Some(window);
                self.publish(held.window.as_ref(), None, live);
                true
            }
            Err(error) => {
                let refused = matches!(
                    error.data.kind,
                    ErrorKind::CloudRefused | ErrorKind::NotSignedIn | ErrorKind::NotFound
                );
                if refused {
                    *held = Held {
                        failures: held.failures,
                        ..Held::default()
                    };
                }
                match &held.window {
                    Some(window) => self.publish(Some(window), None, false),
                    None => self.publish(None, Some(error), false),
                }
                false
            }
        }
    }

    async fn stream(&self, source: &impl Source, held: &mut Held) -> Ended {
        // Cloud names the source; it is never guessed.
        let reported = held.window.as_ref().and_then(Window::source);
        let Some(name) = source.named().map(str::to_string).or(reported) else {
            return Ended::Unnamed;
        };
        let resumed = held.cursor.is_some();
        let mut frames = match source.open(&name, held.cursor.as_deref()).await {
            Ok(frames) => frames,
            Err(refused) => return Ended::Refused(refused),
        };
        loop {
            let frame = tokio::select! {
                frame = frames.recv() => frame,
                () = tokio::time::sleep(POLL) => {
                    if self.unwanted(source) {
                        return Ended::Unwanted;
                    }
                    continue;
                }
            };
            if !source.current() {
                return Ended::Unwanted;
            }
            match frame {
                None => return Ended::Lost,
                Some(Frame::Ready) if resumed => {
                    self.publish(held.window.as_ref(), None, true);
                }
                Some(Frame::Ready) => {
                    // Frames on an older page could leave a gap unseen.
                    if !self.load(source, held, true).await {
                        return Ended::Lost;
                    }
                }
                Some(Frame::Events {
                    events,
                    removed,
                    cursor,
                }) => {
                    let Some(window) = held.window.as_mut() else {
                        return Ended::Lost;
                    };
                    window.apply(events, &removed);
                    held.cursor = cursor.or(held.cursor.take());
                    if window.len() > self.limit * GROWTH {
                        held.cursor = None;
                        return Ended::Resync;
                    }
                    // Shown whole: an advance's removals come with its cursor.
                    self.publish(held.window.as_ref(), None, true);
                }
                Some(Frame::Resync) => {
                    held.cursor = None;
                    return Ended::Resync;
                }
                Some(Frame::End { renew, cursor }) => {
                    held.cursor = cursor.or(held.cursor.take());
                    return if renew { Ended::Renew } else { Ended::Lost };
                }
            }
        }
    }
}

/// The wait before the next stream: 1, 2, 4… up to 30 seconds, and never
/// less than Cloud asked for.
fn wait(failures: u32, asked: Option<Duration>) -> Duration {
    let backoff = Duration::from_secs(1 << failures.min(5)).min(LONGEST_BACKOFF);
    backoff.max(asked.unwrap_or_default().min(UNSUPPORTED))
}

#[cfg(test)]
mod tests;
