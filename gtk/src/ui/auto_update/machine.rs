//! The automatic install's schedule, kept apart from GTK so every step of it
//! is tested: planned, due, weighed, started, held after staging, finished.
//! The Mac's counterpart is `AppAutoInstall.Schedule` in
//! `macos/Sources/RelayDesktop/AppAutoInstallSchedule.swift`.
use super::policy::{self, Hold, Moment};
use crate::updates::Release;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The install waiting for its moment.
pub struct Scheduled {
    pub release: Release,
    /// When a spawn or an upload in flight first held it, since nothing was
    /// in flight.
    pub handover_since: Option<Instant>,
    pub generation: u64,
}

/// A verified release already on this computer, waiting for its install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// Unpacked beside the running version (Linux per-user install).
    Tree(PathBuf),
    /// The verified Debian package, saved for the package manager.
    Package(PathBuf),
    /// Downloaded and verified only (Windows): Update downloads it again.
    #[cfg_attr(not(windows), allow(dead_code))]
    Verified,
}

#[derive(Default)]
pub struct Schedule {
    pub current: Option<Scheduled>,
    pub generation: u64,
    /// The version an automatic install is running for.
    pub installing: Option<String>,
    /// Whether the [`policy::CHECK_INTERVAL`] checks run.
    pub checking: bool,
    /// The version prepared ahead of its install, and what was prepared.
    pub prepared: Option<(String, Prepared)>,
    /// The version whose "ready to install" notice was sent (a manual
    /// install's, sent once per version).
    pub offered: Option<String>,
}

/// What planning an install did.
#[derive(Debug, PartialEq, Eq)]
pub enum Scheduling {
    /// A new schedule: its notice goes out, then the install is due.
    New(u64),
    /// That version is already scheduled.
    Unchanged,
    /// An automatic install is running.
    Busy,
}

impl Schedule {
    /// A check planned an automatic install of `release`. Every new schedule
    /// (after Later, a failure, or another plan) sends its notice again.
    pub fn plan_install(&mut self, release: Release) -> Scheduling {
        if self.installing.is_some() {
            return Scheduling::Busy;
        }
        if self.scheduled(&release.version) {
            return Scheduling::Unchanged;
        }
        self.generation += 1;
        self.current = Some(Scheduled {
            release,
            handover_since: None,
            generation: self.generation,
        });
        Scheduling::New(self.generation)
    }

    fn scheduled(&self, version: &str) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.release.version == version)
    }

    /// No automatic install until a check plans one again: any plan but
    /// Install, Later, Update, or a different release on offer. Returns the
    /// version that was scheduled.
    pub fn cancel(&mut self) -> Option<String> {
        self.generation += 1;
        self.current.take().map(|current| current.release.version)
    }

    fn current(&mut self, generation: u64) -> Option<&mut Scheduled> {
        self.current
            .as_mut()
            .filter(|current| current.generation == generation)
    }

    /// The install `generation` is due while `offered` is the release on
    /// offer (`None` when none is). A different offer, or none, cancels it.
    pub fn due(&mut self, generation: u64, offered: Option<&str>) -> Option<Release> {
        let release = self.current(generation)?.release.clone();
        if offered != Some(release.version.as_str()) {
            self.cancel();
            return None;
        }
        Some(release)
    }

    /// How long a spawn or an upload has held `generation`, as of `now`:
    /// their allowance starts again whenever neither is in flight.
    pub fn handover_waited(
        &mut self,
        generation: u64,
        in_flight: bool,
        now: Instant,
    ) -> Option<Duration> {
        let current = self.current(generation)?;
        if !in_flight {
            current.handover_since = None;
            return Some(Duration::ZERO);
        }
        let since = *current.handover_since.get_or_insert(now);
        Some(now.saturating_duration_since(since))
    }

    /// Whether `generation` may install now; `None` when it was cancelled.
    pub fn weigh(
        &mut self,
        generation: u64,
        window_active: bool,
        spawning: bool,
        uploading: bool,
        now: Instant,
    ) -> Option<Result<(), Hold>> {
        let handover_waited = self.handover_waited(generation, spawning || uploading, now)?;
        Some(policy::moment(&Moment {
            window_active,
            spawning,
            uploading,
            handover_waited,
        }))
    }

    /// Starts installing `generation`, unless it was cancelled or an install
    /// (`busy`: one the person started included) is running. The schedule
    /// stays, so a hold found after staging keeps it.
    pub fn start(&mut self, generation: u64, busy: bool) -> Option<Release> {
        if busy || self.installing.is_some() {
            return None;
        }
        let release = self.current(generation)?.release.clone();
        self.installing = Some(release.version.clone());
        Some(release)
    }

    /// The tree prepared for `version`, when it is.
    pub fn prepared_tree(&self, version: &str) -> Option<PathBuf> {
        match &self.prepared {
            Some((prepared, Prepared::Tree(tree))) if prepared == version => Some(tree.clone()),
            _ => None,
        }
    }

    /// What staging gave for `version`: kept for the next attempt. Returns
    /// whether the schedule still stands (Later or Update may have come
    /// meanwhile).
    pub fn staged(&mut self, generation: u64, version: &str, tree: PathBuf) -> bool {
        self.prepared = Some((version.to_owned(), Prepared::Tree(tree)));
        if self.current(generation).is_some() {
            return true;
        }
        self.installing = None;
        false
    }

    /// Held after staging: the staged tree stays and the schedule waits
    /// again.
    pub fn held(&mut self, generation: u64) -> bool {
        self.installing = None;
        self.current(generation).is_some()
    }

    /// An install ended (installed or failed): returns the automatic one's
    /// version. A tree it staged is not used again: the next attempt
    /// downloads and counts afresh.
    pub fn finish(&mut self) -> Option<String> {
        self.current = None;
        self.generation += 1;
        if matches!(self.prepared, Some((_, Prepared::Tree(_)))) {
            self.prepared = None;
        }
        self.installing.take()
    }

    /// A manual install's release was prepared: whether its notice is new.
    pub fn ready(&mut self, version: &str, prepared: Prepared) -> bool {
        self.prepared = Some((version.to_owned(), prepared));
        self.offered.replace(version.to_owned()).as_deref() != Some(version)
    }
}
