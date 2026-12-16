use super::policy::*;
use crate::updates::feed::{Arch, Asset, Channel, Kind, Manifest, Platform};
use crate::updates::{FeedRelease, Release};
use agent_relay_desktop_core::install::InstallKind;
use serde_json::json;
use std::time::Duration;

const INSTALLED: &str = "2026.12.13";

fn asset() -> Asset {
    Asset {
        id: "a1".into(),
        name: "agent-relay-linux-x64.tar.gz".into(),
        platform: Platform::Linux,
        arch: Arch::X64,
        os_floor: None,
        kind: Kind::Tarball,
        size: 1,
        sha256: "0".repeat(64),
    }
}

/// A release as the signed feed or (`signed: false`) GitHub gives it.
pub(super) fn release(version: &str, signed: bool) -> Release {
    Release {
        version: version.into(),
        tarball_url: "https://example.invalid/a.tar.gz".into(),
        tarball_checksum_url: String::new(),
        deb_url: None,
        deb_checksum_url: None,
        page_url: "https://example.invalid".into(),
        feed: signed.then(|| FeedRelease {
            manifest: Manifest {
                schema: 1,
                profile: "m5lxqm2osk".into(),
                channel: Channel::Stable,
                version: version.into(),
                published_at: "2026-12-16T00:00:00Z".into(),
                notes: String::new(),
                download_hosts: Vec::new(),
                assets: vec![asset()],
            },
            archive: asset(),
            package: None,
        }),
    }
}

fn plan_for(release: &Release, attempts: Option<&Attempts>) -> Plan {
    plan(
        true,
        &Candidate {
            release,
            installed: INSTALLED,
            kind: InstallKind::Tarball,
            restart_keeps_agents: Ok(()),
            attempts,
        },
    )
}

#[test]
fn only_the_listed_profiles_install_by_themselves() {
    assert_eq!(PROFILES, ["m5lxqm2osk", "aae2e"]);
    assert!(enabled_for("m5lxqm2osk"));
    assert!(enabled_for("aae2e"));
    // The stock build's profile id is empty.
    assert!(!enabled_for(""));
    assert!(!enabled_for(crate::build_profile::profile_id()));
    assert!(!enabled_for("aae2e-other"));
    assert!(!enabled_for("daivmdnbbc"));
    assert!(!enabled_for("f6b9x4unfg"));
}

#[test]
fn off_changes_nothing() {
    let newer = release("2026.12.14", true);
    let candidate = Candidate {
        release: &newer,
        installed: INSTALLED,
        kind: InstallKind::Tarball,
        restart_keeps_agents: Ok(()),
        attempts: None,
    };
    assert_eq!(plan(false, &candidate), Plan::Off);
    assert_eq!(plan_for(&newer, None), Plan::Install);
}

#[test]
fn refuses_a_release_outside_the_signed_feed() {
    let Plan::Refused(message) = plan_for(&release("2026.12.14", false), None) else {
        panic!("an unsigned release must be refused");
    };
    assert!(message.contains("signed release feed"), "{message}");
}

#[test]
fn never_installs_the_same_an_older_or_a_beta_version() {
    for version in [INSTALLED, "2026.12.12", "2025.1.1", "2026.12.14-beta.1"] {
        assert_eq!(
            plan_for(&release(version, true), None),
            Plan::Off,
            "{version}"
        );
        assert_eq!(
            plan_for(&release(version, false), None),
            Plan::Off,
            "{version}"
        );
    }
}

#[test]
fn a_package_or_a_source_build_does_not_install_by_itself() {
    let newer = release("2026.12.14", true);
    let with = |kind| {
        plan(
            true,
            &Candidate {
                release: &newer,
                installed: INSTALLED,
                kind,
                restart_keeps_agents: Ok(()),
                attempts: None,
            },
        )
    };
    assert_eq!(with(InstallKind::Deb), Plan::Manual(SYSTEM_PACKAGE));
    assert_eq!(with(InstallKind::Source), Plan::Off);
}

#[test]
fn no_install_where_a_restart_would_stop_agents() {
    let newer = release("2026.12.14", true);
    for why in [NO_USER_SERVICE, WINDOWS_UNPROVEN] {
        let planned = plan(
            true,
            &Candidate {
                release: &newer,
                installed: INSTALLED,
                kind: InstallKind::Tarball,
                restart_keeps_agents: Err(why),
                attempts: None,
            },
        );
        assert_eq!(planned, Plan::Manual(why));
        assert!(ready("2026.12.14", why).contains(why));
    }
}

#[test]
fn retries_stop_after_three_attempts_per_version() {
    let newer = release("2026.12.14", true);
    let mut attempts = None;
    for count in 1..=MAX_ATTEMPTS {
        assert_eq!(plan_for(&newer, attempts.as_ref()), Plan::Install);
        let begun = Attempts::begin(attempts.as_ref(), "2026.12.14");
        assert_eq!(begun.count, count);
        attempts = Some(begun.failed(".the download was cut off."));
    }
    let Plan::GaveUp(message) = plan_for(&newer, attempts.as_ref()) else {
        panic!("a fourth attempt must not start");
    };
    assert!(
        message.contains("3 attempts (the download was cut off)"),
        "{message}"
    );
    // A newer version starts its own count.
    let next = release("2026.12.15", true);
    assert_eq!(plan_for(&next, attempts.as_ref()), Plan::Install);
    assert_eq!(Attempts::begin(attempts.as_ref(), "2026.12.15").count, 1);
}

#[test]
fn attempts_survive_a_restart_through_preferences() {
    let attempts = Attempts::begin(None, "2026.12.14").failed("no space");
    assert_eq!(Attempts::read(Some(&attempts.value())), Some(attempts));
    assert_eq!(Attempts::read(None), None);
    assert_eq!(Attempts::read(Some(&json!("garbage"))), None);
    assert_eq!(
        Attempts::read(Some(&json!({"version": "2026.12.14", "count": 2}))),
        Some(Attempts {
            version: "2026.12.14".into(),
            count: 2,
            error: None
        })
    );
}

fn at(window_active: bool, spawning: bool, uploading: bool, waited: u64) -> Result<(), Hold> {
    moment(&Moment {
        window_active,
        spawning,
        uploading,
        handover_waited: Duration::from_secs(waited),
    })
}

#[test]
fn waits_for_the_window_a_spawn_and_an_upload() {
    let limit = HANDOVER_WAIT.as_secs();
    assert_eq!(at(false, false, false, 0), Ok(()));
    assert_eq!(at(true, false, false, 0), Err(Hold::Window));
    assert_eq!(at(true, false, false, limit * 10), Err(Hold::Window));
    assert_eq!(at(false, true, true, 0), Err(Hold::Spawn));
    assert_eq!(at(false, false, true, limit - 1), Err(Hold::Upload));
    // Both are recovered after a restart, so they hold it only so long.
    assert_eq!(at(false, true, true, limit), Ok(()));
}

#[test]
fn notices_say_what_happens_next() {
    assert_eq!(
        notice("2026.12.14"),
        "Agent Relay will update to 2026.12.14 in 1 minute. Choose Later to wait, or Update to install now."
    );
    assert_eq!(
        held("2026.12.14", Hold::Spawn.reason()),
        "Agent Relay will update to 2026.12.14 once the agent being started is running. Choose Update to install now."
    );
}
