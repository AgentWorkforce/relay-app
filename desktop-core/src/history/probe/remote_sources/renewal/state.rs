//! What renewal remembers between passes, processes and restarts: the
//! expired login's `expiresAt` (no token, nothing else of it), when attempts
//! started, and when the next may. It is written before each run.
use super::{ENUMERATE_INTERVAL, GRACE_MS};
use agent_relay_node::platform::fs as private_fs;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::path::Path;

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The wait after an episode's first failed attempt; each next one is four
/// times longer, up to [`LONGEST_WAIT`].
const FIRST_WAIT: i64 = 10 * MINUTE;
const LONGEST_WAIT: i64 = 6 * HOUR;
/// Attempts for one expired login, after which it is given up on.
pub(super) const PER_EPISODE: u32 = 4;
/// Attempts in any 24 hours, whatever the episodes.
pub(super) const PER_DAY: usize = 6;
/// How long after a try that found no `claude` to start the next may look.
const NONE_WAIT: i64 = HOUR;
/// A retry this close is soon: nothing for the person to do before it.
const SOON: i64 = 15 * MINUTE;
/// How long an attempt recorded as running is taken to be.
const RUNNING: i64 = 3 * MINUTE;

const FILE: &str = "state.json";
const LOCK: &str = "lock";

/// Where the episode stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// Nothing was decided about a login yet.
    #[default]
    New,
    /// An attempt runs, or the process that made it stopped meanwhile.
    Running,
    /// It failed, and another will be made.
    Waiting,
    /// No attempt will be made.
    GaveUp,
    /// No attempt can be made here for now.
    Skipped,
    Renewed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct State {
    /// The expired login this is about: its `expiresAt`.
    episode: Option<i64>,
    /// Attempts made for it.
    attempts: u32,
    /// When attempts started, for any login, in the last day.
    recent: Vec<i64>,
    /// No attempt before then.
    next_ms: i64,
    /// When the last attempt started.
    started_ms: i64,
    phase: Phase,
    /// When the login was last looked at for a listing.
    looked_ms: i64,
}

/// What the budget says about another attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Budget {
    Allowed,
    /// Waiting out the backoff.
    Later,
    /// The episode's attempts are used up.
    GaveUp,
    /// The day's attempts are used up.
    DayUsed,
}

impl State {
    /// Whether the login is worth reading again: a listing newer than the
    /// last look, or an attempt that has come due. Backoff and giving up
    /// read nothing in between.
    pub(super) fn due_a_look(&self, listed_ms: i64, now: i64) -> bool {
        let coming = matches!(self.phase, Phase::Running | Phase::Waiting | Phase::Skipped);
        listed_ms > self.looked_ms || (coming && now >= self.next_ms)
    }

    pub(super) fn looked(&mut self, now: i64) {
        self.looked_ms = now;
    }

    /// Takes the login that expired at `expired` as the episode, and says
    /// whether an attempt may be made. Only a login that expired later than
    /// the one known is another episode: a rewrite that keeps the expiry, or
    /// an older login put back, changes nothing.
    pub(super) fn begin(&mut self, expired: i64, now: i64) -> Budget {
        // A time in the future (a clock set back) still counts.
        self.recent.retain(|at| now - at < DAY);
        if self.episode.is_none_or(|known| expired > known) {
            self.episode = Some(expired);
            self.attempts = 0;
            self.next_ms = 0;
            self.phase = Phase::New;
        }
        if self.attempts >= PER_EPISODE {
            self.phase = Phase::GaveUp;
            return Budget::GaveUp;
        }
        if self.recent.len() >= PER_DAY {
            self.next_ms = self.recent.iter().min().map_or(now, |at| at + DAY);
            self.phase = Phase::Waiting;
            return Budget::DayUsed;
        }
        if now < self.next_ms {
            return Budget::Later;
        }
        Budget::Allowed
    }

    /// An attempt starts. Counted, and the next one put off, before it runs.
    pub(super) fn started(&mut self, now: i64) {
        self.looked_ms = now;
        self.attempts += 1;
        self.recent.push(now);
        self.started_ms = now;
        self.next_ms = now + wait_after(self.attempts);
        self.phase = Phase::Running;
    }

    /// Nothing can be started here now, and nothing was spent: a Keychain
    /// question could come up.
    pub(super) fn skipped(&mut self, now: i64) {
        self.next_ms = self.next_ms.max(now + NONE_WAIT);
        self.phase = Phase::Skipped;
    }

    /// No `claude` could be started, so nothing was spent.
    pub(super) fn not_launched(&mut self, now: i64) {
        self.attempts -= 1;
        self.recent.pop();
        self.skipped(now);
    }

    /// The attempt ended. The wait counts from its end.
    pub(super) fn finished(&mut self, renewed: bool, now: i64) {
        self.looked_ms = now;
        self.next_ms = now + wait_after(self.attempts);
        self.phase = match renewed {
            true => Phase::Renewed,
            false if self.attempts >= PER_EPISODE => Phase::GaveUp,
            false => Phase::Waiting,
        };
    }

    /// Whether an attempt is running, is about to be made for the listing at
    /// `listed_ms` (the last that worked was at `worked_ms`), or is retried
    /// soon.
    pub(super) fn pending(&self, listed_ms: i64, worked_ms: i64, now: i64) -> bool {
        let within = |from: i64, for_ms: i64| now >= from - MINUTE && now < from + for_ms;
        // A retry waits for a pass to notice it is due.
        let soon = self.next_ms - now <= SOON
            && now < self.next_ms + ENUMERATE_INTERVAL.as_millis() as i64;
        // Nothing was decided about this listing yet, and it is another
        // episode than one that ended.
        let unseen = listed_ms > self.looked_ms && within(listed_ms, GRACE_MS);
        let decided = match self.phase {
            Phase::Running => {
                within(self.started_ms, RUNNING) || (soon && self.attempts < PER_EPISODE)
            }
            Phase::Waiting => soon,
            Phase::New | Phase::Renewed => unseen,
            Phase::GaveUp | Phase::Skipped => false,
        };
        decided || (unseen && worked_ms > self.looked_ms)
    }

    #[cfg(test)]
    pub(super) fn attempts_today(&self) -> usize {
        self.recent.len()
    }
}

/// The wait after attempt number `attempts`.
fn wait_after(attempts: u32) -> i64 {
    let factor = 4_i64.saturating_pow(attempts.saturating_sub(1));
    FIRST_WAIT.saturating_mul(factor).min(LONGEST_WAIT)
}

/// The lock on `folder`, or `None` while another process (or thread) has it.
pub(super) fn lock(folder: &Path) -> Option<std::fs::File> {
    super::private_folder(folder)?;
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true).truncate(false);
    let file = private_fs::no_follow(private_fs::private(&mut options))
        .open(folder.join(LOCK))
        .ok()?;
    file.try_lock_exclusive().ok()?;
    Some(file)
}

/// The state kept in `folder`: new when there is none, `None` when it cannot
/// be read, so a damaged file never lifts the budget.
pub(super) fn load(folder: &Path) -> Option<State> {
    match std::fs::read(folder.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(State::default()),
        Err(_) => None,
    }
}

/// Writes it down durably; false when it could not be.
pub(super) fn save(folder: &Path, state: &State) -> bool {
    serde_json::to_vec(state)
        .is_ok_and(|bytes| private_fs::write_atomic(&folder.join(FILE), &bytes).is_ok())
}
