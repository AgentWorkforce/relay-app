//! What keeps `sessions.activity` cheap when a client asks every two
//! seconds: a reading is kept until the files it came from change (their
//! size or modification time; for a SQLite database, its file and its
//! write-ahead log), and one call computes at most `FRESH_READS` readings
//! anew and starts none after `FRESH_TIME`. A session over that budget keeps
//! its last reading for this call, or reads `unknown` with
//! `reader: "deferred"` when it has none, and is read on a later call.

use super::Seen;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many readings one call computes anew.
pub const FRESH_READS: usize = 24;

/// How long into a call a reading may still start. One reading can take
/// long by itself (a Codex rollout of hundreds of megabytes is read whole).
pub const FRESH_TIME: Duration = Duration::from_millis(150);

/// How long a harness record that could not be found is not looked for again.
const MISSING_FOR: Duration = Duration::from_secs(30);

/// A file's size and modification time; `None` when it is not there.
type Stamp = Vec<Option<(u64, u128)>>;

fn stamp(files: &[&Path]) -> Stamp {
    files
        .iter()
        .map(|path| {
            let metadata = std::fs::metadata(path).ok()?;
            let modified = metadata
                .modified()
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos());
            Some((metadata.len(), modified))
        })
        .collect()
}

/// When `path` was last written, in milliseconds.
pub fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(modified.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

struct Entry<T> {
    stamp: Stamp,
    value: T,
    /// The call that last asked for it.
    call: u64,
}

/// What one call did, for measuring it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallStats {
    pub kept: usize,
    pub read: usize,
    pub deferred: usize,
}

#[derive(Default)]
struct Inner {
    call: u64,
    started: Option<Instant>,
    stats: CallStats,
    seen: HashMap<String, Entry<Seen>>,
    lists: HashMap<String, Entry<Vec<(String, Seen)>>>,
    maps: HashMap<String, Entry<Arc<HashMap<String, Seen>>>>,
    paths: HashMap<String, (Option<PathBuf>, Option<Instant>, u64)>,
}

/// Readings kept between calls.
#[derive(Default)]
pub struct Cache {
    inner: Mutex<Inner>,
    /// No budget: every changed session is read in the call that asks.
    unbounded: bool,
}

impl Cache {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A cache whose calls read everything that changed, however much.
    pub fn unbounded() -> Cache {
        Cache {
            unbounded: true,
            ..Cache::default()
        }
    }

    fn over_budget(&self, inner: &Inner) -> bool {
        !self.unbounded
            && (inner.stats.read >= FRESH_READS
                || inner.started.is_some_and(|started| started.elapsed() > FRESH_TIME))
    }

    /// Starts a call: its budget of fresh readings is whole again.
    pub fn begin(&self) {
        let mut inner = self.inner();
        inner.call += 1;
        inner.started = Some(Instant::now());
        inner.stats = CallStats::default();
    }

    /// Ends a call: what it did not ask for is forgotten, so a session that
    /// ended does not stay.
    pub fn end(&self) {
        let mut inner = self.inner();
        let call = inner.call;
        inner.seen.retain(|_, entry| entry.call == call);
        inner.lists.retain(|_, entry| entry.call == call);
        inner.maps.retain(|_, entry| entry.call == call);
        inner.paths.retain(|_, (_, _, asked)| *asked == call);
    }

    /// What the call under way did.
    pub fn stats(&self) -> CallStats {
        self.inner().stats
    }

    /// `key`'s reading: the kept one while `files` are unchanged, else
    /// `compute`'s, within the call's budget.
    pub fn seen(&self, key: &str, files: &[&Path], compute: impl FnOnce() -> Seen) -> Seen {
        let stamp = stamp(files);
        {
            let mut inner = self.inner();
            let call = inner.call;
            let over_budget = self.over_budget(&inner);
            match inner.seen.get_mut(key) {
                Some(entry) if entry.stamp == stamp || over_budget => {
                    entry.call = call;
                    let value = entry.value.clone();
                    if entry.stamp == stamp {
                        inner.stats.kept += 1;
                    } else {
                        inner.stats.deferred += 1;
                    }
                    return value;
                }
                None if over_budget => {
                    inner.stats.deferred += 1;
                    return Seen::unread("deferred");
                }
                _ => inner.stats.read += 1,
            }
        }
        let value = compute();
        let mut inner = self.inner();
        let call = inner.call;
        inner.seen.insert(
            key.to_string(),
            Entry {
                stamp,
                value: value.clone(),
                call,
            },
        );
        value
    }

    /// A whole store's readings by session, kept while `files` are
    /// unchanged. One store is one reading of the call's budget, and is
    /// read however many the call has made: it is one query.
    pub fn list(
        &self,
        key: &str,
        files: &[&Path],
        compute: impl FnOnce() -> Vec<(String, Seen)>,
    ) -> Vec<(String, Seen)> {
        let stamp = stamp(files);
        {
            let mut inner = self.inner();
            let call = inner.call;
            if let Some(entry) = inner.lists.get_mut(key).filter(|entry| entry.stamp == stamp) {
                entry.call = call;
                let value = entry.value.clone();
                inner.stats.kept += 1;
                return value;
            }
            inner.stats.read += 1;
        }
        let value = compute();
        let mut inner = self.inner();
        let call = inner.call;
        inner.lists.insert(
            key.to_string(),
            Entry {
                stamp,
                value: value.clone(),
                call,
            },
        );
        value
    }

    /// A whole store's readings by session, shared rather than copied: for
    /// a store every session of a harness looks itself up in on every
    /// call. Kept and budgeted as `list` is.
    pub fn map(
        &self,
        key: &str,
        files: &[&Path],
        compute: impl FnOnce() -> HashMap<String, Seen>,
    ) -> Arc<HashMap<String, Seen>> {
        let stamp = stamp(files);
        {
            let mut inner = self.inner();
            let call = inner.call;
            if let Some(entry) = inner.maps.get_mut(key).filter(|entry| entry.stamp == stamp) {
                entry.call = call;
                let value = entry.value.clone();
                inner.stats.kept += 1;
                return value;
            }
            inner.stats.read += 1;
        }
        let value = Arc::new(compute());
        let mut inner = self.inner();
        let call = inner.call;
        inner.maps.insert(
            key.to_string(),
            Entry {
                stamp,
                value: value.clone(),
                call,
            },
        );
        value
    }

    /// Where a session's record is: found once and kept while the file is
    /// there. One that was not found is looked for again after `MISSING_FOR`.
    pub fn path(&self, key: &str, find: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
        {
            let mut inner = self.inner();
            let call = inner.call;
            if let Some((path, missing_since, asked)) = inner.paths.get_mut(key) {
                *asked = call;
                match (&path, missing_since) {
                    (Some(path), _) if path.is_file() => return Some(path.clone()),
                    (None, Some(since)) if since.elapsed() < MISSING_FOR => return None,
                    _ => {}
                }
            }
        }
        let found = find();
        let mut inner = self.inner();
        let call = inner.call;
        let missing_since = found.is_none().then(Instant::now);
        inner
            .paths
            .insert(key.to_string(), (found.clone(), missing_since, call));
        found
    }
}
