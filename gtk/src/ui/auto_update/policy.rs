//! What an automatic install decides, kept apart from GTK so it is tested
//! on its own. The Mac's counterpart is `AppAutoInstall` in
//! `macos/Sources/RelayDesktop/AppAutoInstall.swift`.
use crate::updates::{self, Release};
use agent_relay_desktop_core::install::InstallKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// The build profiles that install a published stable release by
/// themselves, by profile id. Every other build only offers updates.
/// The second is its replica, for proving the automatic path on a signed
/// test build. The Mac's list is identical.
pub const PROFILES: &[&str] = &["m5lxqm2osk", "aae2e"];
/// How often those builds read the release feed, whatever the person chose
/// for automatic checks (others read it daily, when the person lets them).
pub const CHECK_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);
/// How long the notice shows before the install starts.
pub const NOTICE: Duration = Duration::from_secs(60);
/// How often a held install looks again.
pub const RECHECK: Duration = Duration::from_secs(60);
/// The longest a spawn or an upload handover holds the install. Both are
/// recovered after a restart (spawn intents, the upload journal), so this
/// only avoids interrupting them needlessly.
pub const HANDOVER_WAIT: Duration = Duration::from_secs(10 * 60);
/// Installs tried per version before automatic installs stop for it.
pub const MAX_ATTEMPTS: u32 = 3;
/// The preference holding [`Attempts`].
pub const ATTEMPTS_KEY: &str = "automaticInstallAttempts";

/// Whether the build profile `profile` installs updates by itself.
pub fn enabled_for(profile: &str) -> bool {
    PROFILES.contains(&profile)
}

/// The automatic installs tried for one version, kept across restarts so a
/// version that fails is not tried forever.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempts {
    pub version: String,
    pub count: u32,
    #[serde(default)]
    pub error: Option<String>,
}

impl Attempts {
    /// The saved attempts; `None` when there are none or they are unreadable.
    pub fn read(value: Option<&Value>) -> Option<Attempts> {
        serde_json::from_value(value?.clone()).ok()
    }

    pub fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The attempts after starting one more install of `version`: counted
    /// before the install starts, so a crash during it still counts.
    pub fn begin(previous: Option<&Attempts>, version: &str) -> Attempts {
        match previous {
            Some(previous) if previous.version == version => Attempts {
                count: previous.count.saturating_add(1),
                ..previous.clone()
            },
            _ => Attempts {
                version: version.to_owned(),
                count: 1,
                error: None,
            },
        }
    }

    /// These attempts with why the last one failed.
    pub fn failed(&self, error: &str) -> Attempts {
        Attempts {
            error: Some(error.to_owned()),
            ..self.clone()
        }
    }
}

/// What a check that found `release` leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Not this build profile, or nothing to install by itself.
    Off,
    /// Refused: the release did not come through the signed release feed.
    Refused(String),
    /// This install cannot update by itself, for the reason given: the
    /// release is downloaded and verified, then the person chooses Update
    /// now.
    Manual(&'static str),
    /// Stopped after [`MAX_ATTEMPTS`] failed installs of this version.
    GaveUp(String),
    /// Show the notice, then install when nothing holds it.
    Install,
}

/// What [`plan`] weighs.
pub struct Candidate<'a> {
    pub release: &'a Release,
    pub installed: &'a str,
    pub kind: InstallKind,
    /// Whether restarting the core leaves spawned agents running here (see
    /// `docs/native-spawn.md`, "Lifetime"); `Err` says why not.
    pub restart_keeps_agents: Result<(), &'static str>,
    pub attempts: Option<&'a Attempts>,
}

/// What to do about `candidate` in a build where automatic installs are
/// `enabled`. Only a strictly newer stable release from the signed release
/// feed is ever installed.
pub fn plan(enabled: bool, candidate: &Candidate<'_>) -> Plan {
    let version = candidate.release.version.as_str();
    if !enabled || version.contains('-') || !updates::is_newer(version, candidate.installed) {
        return Plan::Off;
    }
    if candidate.release.feed.is_none() {
        return Plan::Refused(format!(
            "Version {version} was not installed automatically: it did not come from the signed release feed."
        ));
    }
    match candidate.kind {
        InstallKind::Tarball => {}
        InstallKind::Deb => return Plan::Manual(SYSTEM_PACKAGE),
        InstallKind::Source => return Plan::Off,
    }
    if let Some(attempts) = candidate
        .attempts
        .filter(|attempts| attempts.version == version)
    {
        if attempts.count >= MAX_ATTEMPTS {
            let reason = attempts.error.as_deref().unwrap_or("it did not finish");
            return Plan::GaveUp(format!(
                "Automatic update to {version} stopped after {MAX_ATTEMPTS} attempts ({}). This version keeps running; choose Update to try again.",
                reason.trim_matches('.')
            ));
        }
    }
    if let Err(why) = candidate.restart_keeps_agents {
        return Plan::Manual(why);
    }
    Plan::Install
}

/// Why restarting the core here would stop spawned agents, by platform.
pub const NO_USER_SERVICE: &str = "Agent Relay is not running as a systemd user service, so restarting it would stop the agents it started";
#[cfg_attr(not(windows), allow(dead_code))]
pub const WINDOWS_UNPROVEN: &str = "on Windows, Agent Relay cannot yet confirm that the agents it started keep running while it restarts";
/// Why a system package is not installed by itself.
pub const SYSTEM_PACKAGE: &str = "installing a system package needs an administrator";

/// A manual install's release while it downloads.
pub fn manual(version: &str, why: &str) -> String {
    format!("Version {version} is available and is being downloaded. It is not installed automatically: {why}.")
}

/// A manual install's release once it is downloaded and verified.
pub fn ready(version: &str, why: &str) -> String {
    format!("Version {version} is downloaded and verified. It is not installed automatically: {why}. Choose Update now to install it.")
}

/// The notification for [`ready`].
pub fn ready_notice(version: &str) -> String {
    format!("Agent Relay {version} is downloaded and verified. Choose Update now to install it.")
}

/// A manual install's release that could not be downloaded ahead.
pub fn not_ready(version: &str, why: &str, error: &str) -> String {
    format!(
        "Version {version} is available but could not be downloaded ahead ({}). It is not installed automatically: {why}. Choose Update now to try again.",
        error.trim_matches('.')
    )
}

/// After Later.
pub fn later(version: &str) -> String {
    format!("Agent Relay will offer to update to {version} again at its next check. Choose Update to install it now.")
}

/// "Automatically check for updates" in a build that installs updates by
/// itself: on, and not the person's to turn off. The Mac shows the same.
pub const SETTING_DETAIL: &str = "Agent Relay checks every 2 hours and installs a new stable version by itself after a 1-minute notice, once you are not using it. Where it cannot restart without stopping your agents, it downloads the update and you choose when to install it.";

/// What the person sees until the install starts.
pub fn notice(version: &str) -> String {
    format!("Agent Relay will update to {version} in 1 minute. Choose Later to wait, or Update to install now.")
}

/// The notice while something holds the install.
pub fn held(version: &str, reason: &str) -> String {
    format!("Agent Relay will update to {version} once {reason}. Choose Update to install now.")
}

/// What holds an install that is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// The person is using the app window.
    Window,
    /// A spawn is in flight.
    Spawn,
    /// An upload is being handed over.
    Upload,
}

impl Hold {
    /// The end of "Agent Relay will update to X once …".
    pub fn reason(self) -> &'static str {
        match self {
            Hold::Window => "you are not using it",
            Hold::Spawn => "the agent being started is running",
            Hold::Upload => "the upload in progress is handed over",
        }
    }
}

impl std::fmt::Display for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for Hold {}

/// What the install waits for, read just before it would start.
pub struct Moment {
    /// The person is using the app window.
    pub window_active: bool,
    /// A spawn is in flight (`spawn-intents.json` lists one).
    pub spawning: bool,
    /// The uploader is handing records over right now.
    pub uploading: bool,
    /// How long a spawn or an upload has held the install.
    pub handover_waited: Duration,
}

/// `Ok` when the install may start now, else what holds it. The person
/// using the window holds it until they leave; a spawn or an upload in
/// flight holds it at most [`HANDOVER_WAIT`].
pub fn moment(moment: &Moment) -> Result<(), Hold> {
    if moment.window_active {
        return Err(Hold::Window);
    }
    if moment.handover_waited < HANDOVER_WAIT {
        if moment.spawning {
            return Err(Hold::Spawn);
        }
        if moment.uploading {
            return Err(Hold::Upload);
        }
    }
    Ok(())
}
