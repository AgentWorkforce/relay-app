//! Automatic installs of a published stable release, for the build
//! profiles in [`policy::PROFILES`] only; every other build offers updates
//! as before.
//!
//! A check that finds a strictly newer stable release in the signed release
//! feed shows a notice ("Agent Relay will update to X in 1 minute", with
//! Later and Update now), then installs it as Update does once nothing holds
//! it: not while the person uses the app, and for at most
//! [`policy::HANDOVER_WAIT`] while a spawn is in flight or an upload is being
//! handed over. What holds it is read again once the release is downloaded
//! and verified, just before the restart. Installing restarts the core as
//! Update does; spawned agents outlive it (`docs/native-spawn.md`,
//! "Lifetime"), so it installs by itself only where that holds, read again
//! just before the restart; elsewhere it downloads and verifies the release
//! and offers Update now. Attempts per version are counted before each
//! install and kept in preferences, so a failing version is tried at most
//! [`policy::MAX_ATTEMPTS`] times.
mod banner;
mod install;
mod machine;
#[cfg(test)]
mod machine_tests;
mod policy;
#[cfg(test)]
mod tests;

pub(super) use banner::SETTINGS_LINK;
pub(super) use policy::SETTING_DETAIL;

use super::app::App;
use super::state::UpdateState;
use crate::build_profile;
use crate::updates::Release;
use agent_relay_desktop_core::install::InstallKind;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use machine::{Schedule, Scheduling};
use policy::{Attempts, Candidate, Hold, Plan, ATTEMPTS_KEY};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Whether this build installs updates by itself.
pub(super) fn enabled() -> bool {
    policy::enabled_for(build_profile::profile_id())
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

/// Whether the person is using the app: any of its windows, a dialog
/// included, is active.
fn in_use() -> bool {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
        .any(|window| window.is_active())
}

impl App {
    /// After a check: plans an automatic install of the release it found,
    /// and cancels a scheduled one when it found none.
    pub(super) fn automatic_update_checked(&self) {
        if !enabled() {
            return;
        }
        if !schedule(|schedule| std::mem::replace(&mut schedule.checking, true)) {
            glib::timeout_add_local(policy::CHECK_INTERVAL, self.on_tick());
        }
        let (release, kind) = self.with_state(|state| {
            let available = state.update_state == UpdateState::Available;
            (state.update_release.clone().filter(|_| available), state.install_kind)
        });
        let Some(release) = release else {
            schedule(Schedule::cancel);
            self.render_update_notices();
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
        let plan = policy::plan(true, &candidate);
        if plan != Plan::Install {
            schedule(Schedule::cancel);
        }
        match plan {
            Plan::Off => self.render_update_notices(),
            Plan::Refused(message) => {
                eprintln!("automatic update: {message}");
                self.update_note(message);
            }
            Plan::GaveUp(message) => self.update_note(message),
            Plan::Manual(why) => self.prepare_update(release, kind, why),
            Plan::Install => self.schedule_automatic_update(release),
        }
    }

    /// Shows `message` under an available update, in Settings and the
    /// window's notice.
    fn update_note(&self, message: String) {
        self.update_state(|state| {
            if state.update_state == UpdateState::Available {
                state.update_message = Some(message);
            }
        });
        self.render_settings();
        self.render_update_notices();
    }

    fn schedule_automatic_update(&self, release: Release) {
        let version = release.version.clone();
        let body = policy::notice(&version);
        match schedule(|schedule| schedule.plan_install(release)) {
            Scheduling::Busy => {}
            // A later check cleared the notice of the one already scheduled.
            Scheduling::Unchanged => self.update_note(body),
            Scheduling::New(generation) => {
                self.notify_update(&body, true);
                self.update_note(body);
                self.automatic_update_after(policy::NOTICE, generation);
            }
        }
    }

    fn automatic_update_after(&self, delay: Duration, generation: u64) {
        glib::timeout_add_local_once(
            delay,
            self.on(move |app| app.automatic_update_due(generation)),
        );
    }

    /// The notice ended: installs now unless something holds it.
    fn automatic_update_due(&self, generation: u64) {
        let offered = self.with_state(|state| {
            (state.update_state == UpdateState::Available)
                .then(|| state.update_release.as_ref().map(|release| release.version.clone()))
                .flatten()
        });
        let Some(release) = schedule(|schedule| schedule.due(generation, offered.as_deref()))
        else {
            // Update was chosen, or a later check replaced the release.
            self.render_update_notices();
            return;
        };
        let window_active = in_use();
        self.blocking(
            install::handovers(self),
            move |app, (spawning, uploading)| {
                let weighed = schedule(|schedule| {
                    schedule.weigh(generation, window_active, spawning, uploading, Instant::now())
                });
                match weighed {
                    None => {}
                    Some(Ok(())) => app.start_automatic_update(generation),
                    Some(Err(hold)) => app.hold_automatic_update(&release.version, hold, generation),
                }
            },
        );
    }

    fn hold_automatic_update(&self, version: &str, hold: Hold, generation: u64) {
        self.update_note(policy::held(version, hold.reason()));
        self.automatic_update_after(policy::RECHECK, generation);
    }

    pub(super) fn save_attempts(&self, attempts: &Attempts) -> std::io::Result<()> {
        self.inner
            .prefs
            .borrow_mut()
            .set(ATTEMPTS_KEY, attempts.value())
    }

    /// An install failed: an automatic one records why, for the next check,
    /// whose new schedule sends its notice again.
    pub(super) fn automatic_update_failed(&self, error: &str) {
        let Some(version) = schedule(Schedule::finish) else {
            return;
        };
        if let Some(attempts) = Attempts::read(self.prefs().get(ATTEMPTS_KEY))
            .filter(|attempts| attempts.version == version)
        {
            let _ = self.save_attempts(&attempts.failed(error));
        }
    }

    /// Later: no automatic install until the next check, which sends its
    /// notice again.
    pub(super) fn automatic_update_later(&self) {
        if schedule(|schedule| schedule.installing.is_some()) {
            return;
        }
        if let Some(version) = schedule(Schedule::cancel) {
            self.update_note(policy::later(&version));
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
}
