//! What the library is built with: the resolved RelayHistory version, and no
//! version of its own.
#[path = "../build_version.rs"]
mod build_version;

use agent_relay_desktop_core::history::HISTORY_VERSION;

/// The library is compiled without a version or revision, so its build
/// output is reused from one version to the next: only the executable's
/// package is stamped (`probe/build.rs`, `probe/tests/build_identity.rs`).
#[test]
fn the_library_carries_no_build_identity_of_its_own() {
    assert_eq!(
        agent_relay_node::build_info::get(),
        agent_relay_node::build_info::UNSTAMPED
    );
    assert!(option_env!("RELAY_DESKTOP_VERSION").is_none());
}

#[test]
fn history_version_matches_the_resolved_dependency() {
    let lock = include_str!("../Cargo.lock");
    assert!(lock.contains(&format!(
        "name = \"ai-hist\"\nversion = \"{HISTORY_VERSION}\""
    )));
}

#[test]
fn development_identity_discards_release_suffixes() {
    for release in [
        "2026.10.5",
        "2026.10.5-rc.1",
        "2026.10.5+build.42",
        "2026.10.5-rc.1+build.42",
    ] {
        assert_eq!(
            build_version::development_version(release, "abc123"),
            "2026.10.5-dev+abc123",
            "release heading: {release}"
        );
    }
}
