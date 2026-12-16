//! Running an automatic install: download and verify, read again what holds
//! it and whether a restart keeps the agents, then restart. A manual
//! install's release is downloaded and verified ahead, for Update now.
use super::machine::{Prepared, Schedule};
use super::policy::{self, Attempts, Hold, Moment, ATTEMPTS_KEY};
use super::{in_use, restart_keeps_agents, schedule, spawning, App};
use crate::ui::state::UpdateState;
use crate::ui::update_actions::{with_host, FeedAuth, Updated};
use crate::updates::{self, Release, UpdateError};
use agent_relay_desktop_core::contract::account::Stage;
use agent_relay_desktop_core::contract::method::UploaderStatus;
use agent_relay_desktop_core::install::{self, InstallKind};
use agent_relay_node::relay::contract::NoParams;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the moment just before the restart gave.
enum Final {
    /// Restarted on the new version, or why that failed.
    Switched(Result<PathBuf, UpdateError>),
    /// Something holds the install; whether a spawn or upload is in flight.
    Held(Hold, bool),
    /// A restart would no longer keep the agents, for this reason.
    Lost(&'static str),
}

/// Whether a spawn is in flight and whether an upload is being handed over,
/// read off the main thread.
pub(super) fn handovers(app: &App) -> impl FnOnce() -> (bool, bool) + Send + 'static {
    let bridge = app.bridge().clone();
    let runtime = app.inner.runtime.clone();
    move || {
        let status = runtime.block_on(tokio::time::timeout(
            Duration::from_secs(5),
            bridge.call::<UploaderStatus>(NoParams {}),
        ));
        let uploading = matches!(status, Ok(Ok(status)) if status.stage == Stage::Uploading);
        (spawning(), uploading)
    }
}

impl App {
    /// Nothing held `generation`: downloads and verifies it (or takes what
    /// an earlier attempt staged), then restarts once nothing holds it.
    pub(super) fn start_automatic_update(&self, generation: u64) {
        let busy = self.with_state(|state| state.update_state.busy());
        let Some(release) = schedule(|schedule| schedule.start(generation, busy)) else {
            return;
        };
        let version = release.version.clone();
        let staged = schedule(|schedule| schedule.prepared_tree(&version));
        if staged.is_none() {
            let previous = Attempts::read(self.prefs().get(ATTEMPTS_KEY));
            let attempts = Attempts::begin(previous.as_ref(), &version);
            // Counted before installing; unsaved, nothing bounds the retries.
            if let Err(error) = self.save_attempts(&attempts) {
                schedule(Schedule::finish);
                self.update_note(format!(
                    "Version {version} was not installed automatically: its attempts could not be saved ({error}). Choose Update to install it."
                ));
                return;
            }
        }
        self.update_state(|state| state.update_state = UpdateState::Downloading);
        self.render_settings();
        if let Some(tree) = staged {
            return self.before_restart(generation, version, tree);
        }
        let auth = self.feed_auth();
        self.blocking(
            move || stage(&auth, &release),
            move |app, staged| match staged {
                Err(error) => app.update_finished(Err(error)),
                Ok(tree) if schedule(|schedule| schedule.staged(generation, &version, tree.clone())) => {
                    app.before_restart(generation, version, tree)
                }
                Ok(_) => app.automatic_update_waits(),
            },
        );
    }

    /// Just before the restart: what holds the install, and whether a
    /// restart keeps the agents, read again.
    fn before_restart(&self, generation: u64, version: String, tree: PathBuf) {
        let window_active = in_use();
        let since = schedule(|schedule| {
            schedule
                .current
                .as_ref()
                .filter(|current| current.generation == generation)
                .and_then(|current| current.handover_since)
        });
        let handovers = handovers(self);
        let switching = version.clone();
        let kept = tree.clone();
        self.blocking(
            move || {
                let (spawning, uploading) = handovers();
                if let Err(why) = restart_keeps_agents() {
                    return Final::Lost(why);
                }
                let in_flight = spawning || uploading;
                let handover_waited = since
                    .filter(|_| in_flight)
                    .map_or(Duration::ZERO, |at| at.elapsed());
                let moment = Moment {
                    window_active,
                    spawning,
                    uploading,
                    handover_waited,
                };
                match policy::moment(&moment) {
                    Err(hold) => Final::Held(hold, in_flight),
                    Ok(()) => Final::Switched(switch(&switching, &kept)),
                }
            },
            move |app, done| match done {
                Final::Switched(result) => app.update_finished(result.map(Updated::Installed)),
                Final::Held(hold, in_flight) => {
                    let waiting = schedule(|schedule| {
                        let waiting = schedule.held(generation);
                        schedule.handover_waited(generation, in_flight, Instant::now());
                        waiting
                    });
                    app.automatic_update_waits();
                    if waiting {
                        app.hold_automatic_update(&version, hold, generation);
                    }
                }
                Final::Lost(why) => {
                    let new = schedule(|schedule| {
                        schedule.installing = None;
                        schedule.cancel();
                        schedule.ready(&version, Prepared::Tree(tree))
                    });
                    app.update_ready(&version, why, new);
                }
            },
        );
    }

    /// Back to the update on offer, its staged release kept.
    fn automatic_update_waits(&self) {
        self.update_state(|state| state.update_state = UpdateState::Available);
        self.render_settings();
    }

    /// A release this install does not install by itself: downloads and
    /// verifies it, then offers Update now.
    pub(super) fn prepare_update(&self, release: Release, kind: InstallKind, why: &'static str) {
        let version = release.version.clone();
        if schedule(|schedule| schedule.prepared.as_ref().is_some_and(|(at, _)| *at == version)) {
            return self.update_ready(&version, why, false);
        }
        self.update_note(policy::manual(&version, why));
        // Busy meanwhile, so Update waits for it rather than racing it.
        self.update_state(|state| state.update_state = UpdateState::Downloading);
        self.render_settings();
        let auth = self.feed_auth();
        self.blocking(
            move || prepare(&auth, &release, kind),
            move |app, prepared| {
                app.automatic_update_waits();
                match prepared {
                    Ok(prepared) => {
                        let new = schedule(|schedule| schedule.ready(&version, prepared));
                        app.update_ready(&version, why, new);
                    }
                    Err(error) => {
                        app.update_note(policy::not_ready(&version, why, &error.to_string()))
                    }
                }
            },
        );
    }

    /// Offers Update now for `version`, downloaded and verified; notifies
    /// when the offer is `new`.
    fn update_ready(&self, version: &str, why: &str, new: bool) {
        self.automatic_update_waits();
        self.update_note(policy::ready(version, why));
        if new {
            self.notify_update(&policy::ready_notice(version), false);
        }
    }

    /// Update was chosen: cancels a scheduled automatic install, and
    /// installs from a release already downloaded and verified. Returns
    /// whether it took the install.
    pub(in crate::ui) fn automatic_update_chosen(&self, release: &Release, kind: InstallKind) -> bool {
        schedule(Schedule::cancel);
        let prepared = schedule(|schedule| schedule.prepared.clone())
            .filter(|(version, _)| *version == release.version)
            .map(|(_, prepared)| prepared);
        match (prepared, kind) {
            (Some(Prepared::Package(path)), InstallKind::Deb) if path.exists() => {
                self.update_finished(Ok(Updated::Downloaded(path)));
                true
            }
            (Some(Prepared::Tree(tree)), InstallKind::Tarball) if tree.exists() => {
                let version = release.version.clone();
                self.blocking(
                    move || switch(&version, &tree),
                    |app, result| app.update_finished(result.map(Updated::Installed)),
                );
                true
            }
            _ => false,
        }
    }
}

/// Downloads, verifies and unpacks `release` beside the running version.
#[cfg(unix)]
fn stage(auth: &FeedAuth, release: &Release) -> Result<PathBuf, UpdateError> {
    with_host(auth, |host| {
        let exe = install::current_exe().map_err(|error| UpdateError::new(error.to_string()))?;
        updates::stage_tarball(release, &install::install_root(&exe, &host.home), host)
    })
}

/// Restarts the core on `tree`; a failed restart goes back to the running
/// version.
#[cfg(unix)]
fn switch(version: &str, tree: &Path) -> Result<PathBuf, UpdateError> {
    let host = updates::Host::system().map_err(|error| UpdateError::new(error.to_string()))?;
    updates::switch_tarball(version, tree, &updates::default_unit_path(&host.home), &host)
}

/// Windows never installs by itself ([`policy::WINDOWS_UNPROVEN`]) and its
/// install stages and switches in one step, so nothing is staged ahead.
#[cfg(windows)]
fn stage(_auth: &FeedAuth, _release: &Release) -> Result<PathBuf, UpdateError> {
    Err(unproven())
}

#[cfg(windows)]
fn switch(_version: &str, _tree: &Path) -> Result<PathBuf, UpdateError> {
    Err(unproven())
}

#[cfg(windows)]
fn unproven() -> UpdateError {
    UpdateError::new(format!(
        "Agent Relay was not updated automatically: {}.",
        policy::WINDOWS_UNPROVEN
    ))
}

/// What Update now installs from: the package, the unpacked tree, or on
/// Windows the zip verified only (Update downloads it again).
fn prepare(auth: &FeedAuth, release: &Release, kind: InstallKind) -> Result<Prepared, UpdateError> {
    if kind == InstallKind::Deb {
        return with_host(auth, |host| updates::download_deb(release, None, host))
            .map(Prepared::Package);
    }
    #[cfg(unix)]
    return stage(auth, release).map(Prepared::Tree);
    #[cfg(windows)]
    return with_host(auth, |host| updates::cloud::verify_archive(release, host))
        .map(|()| Prepared::Verified);
}
