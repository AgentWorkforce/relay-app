//! Codex threads taken off the relay stay off it until there is new
//! activity in them.
//!
//! The core's unregister drops a registration and records nothing about its
//! session, so the next auto-activation pass (one a Codex Stop hook starts at
//! once, among them) would admit the same thread again under a fresh
//! automatic name. A rotated-away lead's thread then holds a name next to
//! the lead's fresh session. This journal is what keeps it off: every pass
//! compares the registrations with the ones it saw last, and a Codex thread
//! whose unarchived registration disappeared is retired. That includes one
//! the core had already marked ended (`missing_since`): a supervisor stops
//! the session before it unregisters it, and the core may notice the stop in
//! between. A core's own removal of an ended automatic registration retires
//! its thread too, which is harmless: activity re-admits it. Retired threads are left out of what the session policy
//! admits ([`without`]).
//!
//! A retired thread comes back by itself only on activity well after it was
//! retired: its provider records an update [`SETTLE_MS`] or more later, so
//! the last writes of the turn being stopped do not count. Joining by hand
//! (`join_relay`, or a person adding it) registers it again; seeing it
//! registered clears its mark. Marks are saved in `FILE` beside the core's
//! store, so a restart keeps them, and are forgotten after [`KEEP_MS`].

use agent_relay_node::relay::admission::Admission;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::state::now_ms;
use agent_relay_node::relay::store::{Registration, SessionKind, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The journal, in the app data directory.
pub const FILE: &str = "retired-codex-threads.json";
/// How long after its retirement a thread's own updates are still taken to
/// be the stopped turn's, not new activity.
pub const SETTLE_MS: i64 = 5 * 60 * 1000;
/// How long a mark is kept: a thread idle for this long is no longer
/// expected to be anyone's rotated-away session.
pub const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    /// Retired Codex thread ids (lowercase), each with when it was retired,
    /// in milliseconds since the epoch.
    threads: BTreeMap<String, i64>,
}

#[derive(Default)]
struct State {
    saved: Saved,
    /// Codex thread ids registered at the last observation, each with
    /// whether its registration was unarchived: only those are retired when
    /// they go. `None` until the first observation of this process.
    registered: Option<BTreeMap<String, bool>>,
    /// The marks changed and are not saved yet.
    unsaved: bool,
}

/// The retired Codex threads, saved in `path` (none in a test).
#[derive(Default)]
pub struct RetiredThreads {
    path: Option<PathBuf>,
    state: Mutex<State>,
}

/// One Codex registration as [`RetiredThreads::observe`] needs it.
pub struct Seen {
    pub thread: String,
    /// Not archived: going away now is an unregister (an archived one
    /// leaves because its provider archived the session).
    pub unarchived: bool,
}

impl Seen {
    /// The Codex registrations among `registrations`.
    pub fn of<'a>(registrations: impl IntoIterator<Item = &'a Registration>) -> Vec<Seen> {
        registrations
            .into_iter()
            .filter(|r| r.target.kind == SessionKind::Codex)
            .map(|r| Seen {
                thread: r.target.id.to_ascii_lowercase(),
                unarchived: r.archived_at.is_none(),
            })
            .collect()
    }
}

impl RetiredThreads {
    /// The marks saved in `app_data_dir`; none when there are none or they
    /// cannot be read.
    pub fn open(app_data_dir: &Path) -> RetiredThreads {
        let path = app_data_dir.join(FILE);
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        RetiredThreads {
            path: Some(path),
            state: Mutex::new(State {
                saved,
                ..State::default()
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        // Only plain map writes happen under it: a poisoned guard is whole.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Compares the Codex registrations now (`seen`) with the last ones:
    /// a thread whose unarchived registration went is retired at `now_ms`,
    /// and a registered thread is not retired, however it was registered
    /// (an explicit register never asks the session policy, so it is never
    /// held off, and seeing it ends the mark).
    ///
    /// The first observation of a process only remembers: the registrations
    /// before it are not known, so a registration removed while the Desktop
    /// was stopped, or after its start and before this first pass, is not
    /// retired. Marks saved by an earlier run still apply.
    pub fn observe(&self, seen: Vec<Seen>, now_ms: i64) {
        let mut state = self.state();
        let current: BTreeMap<String, bool> =
            seen.into_iter().map(|s| (s.thread, s.unarchived)).collect();
        let gone: Vec<String> = state
            .registered
            .iter()
            .flatten()
            .filter(|(thread, unarchived)| **unarchived && !current.contains_key(*thread))
            .map(|(thread, _)| thread.clone())
            .collect();
        let before = state.saved.clone();
        for thread in gone {
            state.saved.threads.insert(thread, now_ms);
        }
        for thread in current.keys() {
            state.saved.threads.remove(thread);
        }
        state
            .saved
            .threads
            .retain(|_, retired| now_ms.saturating_sub(*retired) < KEEP_MS);
        state.registered = Some(current);
        if state.saved != before {
            state.unsaved = true;
        }
        self.save(&mut state);
    }

    /// [`Self::observe`] the core's registrations now.
    pub fn observe_core(&self, core: &Core) {
        let seen = core.store.read(|store| Seen::of(&store.registrations));
        self.observe(seen, now_ms());
    }

    /// The retired threads among `targets`.
    pub fn retired(&self, targets: &[Target]) -> Vec<Target> {
        let state = self.state();
        targets
            .iter()
            .filter(|target| state.saved.threads.contains_key(&key(target)))
            .cloned()
            .collect()
    }

    /// Of the retired `targets`, those still held off: without an update
    /// (`updated_ms`, by target) at least [`SETTLE_MS`] after retirement.
    /// One with such an update is not retired any longer.
    pub fn still_retired(
        &self,
        targets: Vec<Target>,
        updated_ms: &HashMap<Target, i64>,
    ) -> BTreeSet<Target> {
        let mut state = self.state();
        let mut held = BTreeSet::new();
        for target in targets {
            let thread = key(&target);
            let Some(retired) = state.saved.threads.get(&thread).copied() else {
                continue;
            };
            let active = updated_ms
                .get(&target)
                .is_some_and(|updated| *updated >= retired.saturating_add(SETTLE_MS));
            if active {
                state.saved.threads.remove(&thread);
                state.unsaved = true;
            } else {
                held.insert(target);
            }
        }
        self.save(&mut state);
        held
    }

    /// Saves the marks when they changed. One that cannot be saved is kept
    /// here and saved by a later pass.
    fn save(&self, state: &mut State) {
        let Some(path) = &self.path else {
            state.unsaved = false;
            return;
        };
        if state.unsaved && write(path, &state.saved).is_ok() {
            state.unsaved = false;
        }
    }
}

/// What the session policy admits ([`super::admitted`]), without the Codex
/// threads still held off the relay. The registrations are observed first,
/// so an unregister just made counts even before its `agents` event reached
/// the watcher. Activity is read from the session directory only for
/// threads that are retired.
pub async fn admitted(
    core: &Core,
    policy: &super::UploaderPolicy,
    targets: Vec<Target>,
) -> Admission {
    let (uploader, uploads) = (&policy.uploader, &*policy.uploads);
    let retired = &uploads.retired;
    retired.observe_core(core);
    let candidates = retired.retired(&targets);
    let admission = super::admitted(core, uploader, uploads, targets.clone()).await;
    if candidates.is_empty() {
        return admission;
    }
    let sessions = core.plugins.sessions.clone();
    let wanted = candidates.clone();
    let updated = tokio::task::spawn_blocking(move || {
        sessions
            .sessions()
            .into_iter()
            .filter(|session| wanted.contains(&session.target))
            .filter_map(|session| Some((session.target, session.updated_at_ms?)))
            .collect::<HashMap<_, _>>()
    })
    .await
    .unwrap_or_default();
    without(
        admission,
        &targets,
        &retired.still_retired(candidates, &updated),
    )
}

/// `admission` without the `held` targets. Unknown stays unknown: it
/// admits nothing already.
pub fn without(admission: Admission, targets: &[Target], held: &BTreeSet<Target>) -> Admission {
    if held.is_empty() {
        return admission;
    }
    match admission {
        Admission::All => Admission::Only(
            targets
                .iter()
                .filter(|target| !held.contains(*target))
                .cloned()
                .collect(),
        ),
        Admission::Only(admitted) => Admission::Only(
            admitted
                .into_iter()
                .filter(|target| !held.contains(target))
                .collect(),
        ),
        unknown @ Admission::Unknown(_) => unknown,
    }
}

/// The journal key of a Codex target: its thread id, lowercase. Other
/// targets are never retired.
fn key(target: &Target) -> String {
    if target.kind == SessionKind::Codex {
        target.id.to_ascii_lowercase()
    } else {
        String::new()
    }
}

fn write(path: &Path, saved: &Saved) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let staged = path.with_extension("json.tmp");
    std::fs::create_dir_all(parent)?;
    std::fs::write(&staged, serde_json::to_vec(saved)?)?;
    std::fs::rename(&staged, path)
}
