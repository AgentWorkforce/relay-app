//! The executable reports the desktop's build, not relay's crate version:
//! `build.rs` stamps this checkout's release or development version and
//! revision, and `main` hands them to the core before anything reads them.
#[path = "../../build_version.rs"]
mod build_version;

use agent_relay_desktop_core::agent_relay_node;
use std::process::Command;

const VERSION: &str = env!("RELAY_DESKTOP_VERSION");
const BUILD_REVISION: &str = env!("RELAY_DESKTOP_REVISION");
const PROBE: &str = env!("CARGO_BIN_EXE_agent-relay-desktop-probe");

#[test]
fn build_identity_is_a_desktop_release_or_git_development_build() {
    if let Some(release) = option_env!("AGENT_RELAY_PROBE_VERSION").filter(|s| !s.is_empty()) {
        assert_eq!(VERSION, release);
    } else {
        let base = include_str!("../../../CHANGELOG.md")
            .lines()
            .find_map(|line| line.strip_prefix("## v"))
            .unwrap()
            .trim();
        assert_eq!(
            VERSION,
            build_version::development_version(base, BUILD_REVISION),
            "the core must report the desktop's CalVer, not relay's crate version"
        );
    }
    // This checkout's revision, not the pinned relay commit's.
    let output = Command::new("git")
        .args([
            "-C",
            env!("CARGO_MANIFEST_DIR"),
            "rev-parse",
            "--short=12",
            "HEAD",
        ])
        .output();
    if let Some(output) = output.ok().filter(|output| output.status.success()) {
        assert_eq!(
            BUILD_REVISION,
            String::from_utf8_lossy(&output.stdout).trim()
        );
    }
}

/// The library has no version of its own, so a `main` that did not stamp
/// would report the placeholder: the executable reports the stamp instead.
#[test]
fn the_executable_reports_the_stamped_version() {
    assert_ne!(VERSION, agent_relay_node::build_info::UNSTAMPED.version);
    for argument in ["--version", "-V"] {
        let output = Command::new(PROBE).arg(argument).output().unwrap();
        assert!(output.status.success(), "{argument}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("agent-relay-probe {VERSION}\n"),
            "{argument}"
        );
    }
}
