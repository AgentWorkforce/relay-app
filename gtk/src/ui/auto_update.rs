//! Automatic installs of a published stable release, for the build
//! profiles in [`policy::PROFILES`] only; every other build offers updates
//! as before.
//!
//! A check that finds a strictly newer stable release in the signed release
//! feed shows a notice ("Agent Relay will update to X in 1 minute", with
//! Later), then installs it as Update does once nothing holds it: not while
//! the person uses the window, and for at most [`policy::HANDOVER_WAIT`]
//! while a spawn is in flight or an upload is being handed over. Installing
//! restarts the core as Update does; spawned agents outlive it
//! (`docs/native-spawn.md`, "Lifetime"), so it installs by itself only where
//! that holds. Attempts per version are counted before each install and
//! kept in preferences, so a failing version is tried at most
//! [`policy::MAX_ATTEMPTS`] times.
mod policy;
#[cfg(test)]
mod tests;

use super::app::App;
use super::state::UpdateState;
use super::widgets::button;
use crate::build_profile;
use crate::updates::Release;
use agent_relay_desktop_core::contract::account::Stage;
use agent_relay_desktop_core::contract::method::UploaderStatus;
use agent_relay_desktop_core::install::InstallKind;
use agent_relay_node::relay::contract::connection::CoreNotification;
use agent_relay_node::relay::contract::NoParams;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use policy::{Attempts, Candidate, Hold, Moment, Plan, ATTEMPTS_KEY};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Whether this build installs updates by itself.
pub(super) fn enabled() -> bool {
    policy::enabled_for(build_profile::profile_id())
}

/// The install waiting for its moment.
struct Scheduled {
    release: Release,
    /// When a spawn or an upload first held it.
    handover_since: Option<Instant>,
    generation: u64,
}

#[derive(Default)]
struct Schedule {
    current: Option<Scheduled>,
    generation: u64,
    /// The version an automatic install is running for.
    installing: Option<String>,
    /// The version whose notice was last sent.
    notified: Option<String>,
    /// Whether the [`policy::CHECK_INTERVAL`] checks run.
    checking: bool,
}

thread_local! {
    // The GTK main thread's only.
    static SCHEDULE: RefCell<Schedule> = RefCell::default();
}

fn schedule<T>(body: impl FnOnce(&mut Schedule) -> T) -> T {
    SCHEDULE.with(|schedule| body(&mut schedule.borrow_mut()))
}

/// Whether restarting the core keeps the agents it started: on Linux only
/// when it runs as the systemd user service, whose spawns run in scopes of
/// their own.
#[cfg(unix)]
fn restart_keeps_agents() -> Result<(), &'static str> {
    let argv = [
        "systemctl",
        "--user",
        "is-active",
        "--quiet",
        "agent-relay.service",
    ];
    match crate::updates::run(&argv, Duration::from_secs(5)) {
        Ok(done) if done.code == Some(0) => Ok(()),
        _ => Err(policy::NO_USER_SERVICE),
    }
}

/// On Windows a spawned agent leaves the core's job only when every job it
/// runs in allows it, which this app cannot confirm for the logon task.
#[cfg(windows)]
fn restart_keeps_agents() -> Result<(), &'static str> {
    Err(policy::WINDOWS_UNPROVEN)
}

/// Whether the core's `spawn-intents.json` lists a spawn in flight.
fn spawning() -> bool {
    let env = |key: &str| std::env::var(key).ok();
    let home = agent_relay_node::platform::home_dir().unwrap_or_default();
    let data = agent_relay_node::relay::app_store::default_data_dir(&env, &home);
    !agent_relay_node::relay::spawn::intents::load(&data).is_empty()
}

impl App {
    /// After a check: plans an automatic install of the release it found.
    pub(super) fn automatic_update_checked(&self) {
        if !enabled() {
            return;
        }
        if !schedule(|schedule| std::mem::replace(&mut schedule.checking, true)) {
            glib::timeout_add_local(policy::CHECK_INTERVAL, self.on_tick());
        }
        let (release, kind) =
            self.with_state(|state| (state.update_release.clone(), state.install_kind));
        let Some(release) = release else {
            return;
        };
        self.blocking(restart_keeps_agents, move |app, keeps| {
            app.plan_automatic_update(release, kind, keeps)
        });
    }

    fn plan_automatic_update(
        &self,
        release: Release,
        kind: InstallKind,
        keeps: Result<(), &'static str>,
    ) {
        let attempts = Attempts::read(self.prefs().get(ATTEMPTS_KEY));
        let candidate = Candidate {
            release: &release,
            installed: agent_relay_node::VERSION,
            kind,
            restart_keeps_agents: keeps,
            attempts: attempts.as_ref(),
        };
        match policy::plan(true, &candidate) {
            Plan::Off => {}
            Plan::Refused(message) => {
                eprintln!("automatic update: {message}");
                self.update_note(message);
            }
            Plan::Manual(message) | Plan::GaveUp(message) => self.update_note(message),
            Plan::Install => self.schedule_automatic_update(release),
        }
    }

    /// Shows `message` under an available update.
    fn update_note(&self, message: String) {
        self.update_state(|state| {
            if state.update_state == UpdateState::Available {
                state.update_message = Some(message);
            }
        });
        self.render_settings();
    }

    fn schedule_automatic_update(&self, release: Release) {
        let version = release.version.clone();
        let Some(generation) = schedule(|schedule| {
            let same = schedule
                .current
                .as_ref()
                .is_some_and(|current| current.release.version == version);
            if same || schedule.installing.is_some() {
                return None;
            }
            schedule.generation += 1;
            schedule.current = Some(Scheduled {
                release,
                handover_since: None,
                generation: schedule.generation,
            });
            Some(schedule.generation)
        }) else {
            // A later check cleared the notice of the one already scheduled.
            if schedule(|schedule| schedule.current.is_some()) {
                self.update_note(policy::notice(&version));
            }
            return;
        };
        let body = policy::notice(&version);
        if schedule(|schedule| schedule.notified.replace(version.clone())) != Some(version) {
            self.inner.desktop.notify(&CoreNotification {
                title: "Agent Relay update".into(),
                body: body.clone(),
                link: None,
            });
        }
        self.update_note(body);
        self.automatic_update_after(policy::NOTICE, generation);
    }

    fn automatic_update_after(&self, delay: Duration, generation: u64) {
        glib::timeout_add_local_once(
            delay,
            self.on(move |app| app.automatic_update_due(generation)),
        );
    }

    /// The notice ended: installs now unless something holds it.
    fn automatic_update_due(&self, generation: u64) {
        let current = schedule(|schedule| {
            schedule
                .current
                .as_ref()
                .filter(|current| current.generation == generation)
                .map(|current| (current.release.clone(), current.handover_since))
        });
        let Some((release, handover_since)) = current else {
            return;
        };
        if self.with_state(|state| state.update_state != UpdateState::Available) {
            // Update was chosen, or a later check replaced the release.
            schedule(|schedule| schedule.current = None);
            return;
        }
        let window_active = self.window().is_active();
        let bridge = self.bridge().clone();
        let runtime = self.inner.runtime.clone();
        self.blocking(
            move || {
                let status = runtime.block_on(tokio::time::timeout(
                    Duration::from_secs(5),
                    bridge.call::<UploaderStatus>(NoParams {}),
                ));
                let uploading =
                    matches!(status, Ok(Ok(status)) if status.stage == Stage::Uploading);
                (spawning(), uploading)
            },
            move |app, (spawning, uploading)| {
                let moment = Moment {
                    window_active,
                    spawning,
                    uploading,
                    handover_waited: handover_since.map_or(Duration::ZERO, |at| at.elapsed()),
                };
                match policy::moment(&moment) {
                    Ok(()) => app.start_automatic_update(release, generation),
                    Err(hold) => app.hold_automatic_update(&release, hold, generation),
                }
            },
        );
    }

    fn hold_automatic_update(&self, release: &Release, hold: Hold, generation: u64) {
        let current = schedule(|schedule| {
            let current = schedule
                .current
                .as_mut()
                .filter(|current| current.generation == generation)?;
            if hold != Hold::Window {
                current.handover_since.get_or_insert_with(Instant::now);
            }
            Some(())
        });
        if current.is_none() {
            return;
        }
        self.update_note(policy::held(&release.version, hold.reason()));
        self.automatic_update_after(policy::RECHECK, generation);
    }

    fn start_automatic_update(&self, release: Release, generation: u64) {
        let started = schedule(|schedule| {
            if schedule.current.as_ref().map(|current| current.generation) != Some(generation) {
                return false;
            }
            schedule.current = None;
            schedule.installing = Some(release.version.clone());
            true
        });
        if !started {
            return;
        }
        let previous = Attempts::read(self.prefs().get(ATTEMPTS_KEY));
        let attempts = Attempts::begin(previous.as_ref(), &release.version);
        // Counted before installing; unsaved, nothing bounds the retries.
        if let Err(error) = self.save_attempts(&attempts) {
            schedule(|schedule| schedule.installing = None);
            self.update_note(format!(
                "Version {} was not installed automatically: its attempts could not be saved ({error}). Choose Update to install it.",
                release.version
            ));
            return;
        }
        self.install_update(release, InstallKind::Tarball);
    }

    fn save_attempts(&self, attempts: &Attempts) -> std::io::Result<()> {
        self.inner
            .prefs
            .borrow_mut()
            .set(ATTEMPTS_KEY, attempts.value())
    }

    /// An install failed: an automatic one records why, for the next check.
    pub(super) fn automatic_update_failed(&self, error: &str) {
        let Some(version) = schedule(|schedule| schedule.installing.take()) else {
            return;
        };
        if let Some(attempts) = Attempts::read(self.prefs().get(ATTEMPTS_KEY))
            .filter(|attempts| attempts.version == version)
        {
            let _ = self.save_attempts(&attempts.failed(error));
        }
    }

    /// Later: no automatic install until the next check.
    fn automatic_update_later(&self) {
        let version = schedule(|schedule| {
            schedule.generation += 1;
            schedule
                .current
                .take()
                .map(|current| current.release.version)
        });
        if let Some(version) = version {
            self.update_note(format!(
                "Agent Relay will offer to update to {version} again at its next check. Choose Update to install it now."
            ));
        }
    }

    /// The [`policy::CHECK_INTERVAL`] check, for as long as the app runs.
    fn on_tick(&self) -> impl Fn() -> glib::ControlFlow + 'static {
        let weak = self.downgrade();
        move || match weak.upgrade() {
            Some(app) => {
                app.check_updates(false);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        }
    }

    /// Software updates' buttons: Later while an automatic install is
    /// scheduled, then `action`.
    pub(super) fn append_update_actions(&self, accessory: &gtk::Box, action: &gtk::Button) {
        let available = self.with_state(|state| state.update_state == UpdateState::Available);
        if available && schedule(|schedule| schedule.current.is_some()) {
            accessory.append(&button("Later", &[], self.on(App::automatic_update_later)));
        }
        accessory.append(action);
    }
}
