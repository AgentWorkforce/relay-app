//! Whether this build shows beta features: the header's Agents tab
//! (`docs/beta-features.md`).
//!
//! The build's own version decides, never a preference: release builds are
//! built with `AGENT_RELAY_PROBE_VERSION` set to the release
//! (`scripts/build-gtk.sh`, `scripts/build-windows.sh`), which
//! `agent_relay_node::version()` carries. A beta release is `YYYY.M.N-beta.K`,
//! the channel `desktop-release.yml` publishes it on; a stable release has
//! no suffix, so a stable build can never show a beta feature. Local and CI
//! builds (`X.Y.Z-dev+<revision>`) count as beta. The Mac's `BetaFeatures`
//! decides the same from its bundle version; both test
//! `shared/beta-features/cases.json`.
//!
//! Check [`enabled`] at the UI's entry points only, so a feature graduates
//! by deleting its checks and its stable path.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set while a test runs as a stable build; see [`StableForTests`].
static STABLE_FOR_TESTS: AtomicBool = AtomicBool::new(false);

/// Whether this build shows beta features.
pub fn enabled() -> bool {
    !STABLE_FOR_TESTS.load(Ordering::Relaxed) && is_beta_version(agent_relay_node::version())
}

/// Whether a build of `version` shows beta features: a beta release
/// (`-beta.K`) or a development build (`-dev`, `0.0.0`, `development
/// build`). Anything else is stable, an unknown version included.
pub fn is_beta_version(version: &str) -> bool {
    let version = version.trim();
    if version == "0.0.0" || version == "development build" {
        return true;
    }
    let release = version.split('+').next().unwrap_or_default();
    match release.split_once('-') {
        Some((_, pre)) => {
            pre == "dev"
                || pre
                    .strip_prefix("beta.")
                    .is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))
        }
        None => false,
    }
}

/// Makes this process a stable build until dropped, for tests of the
/// stable channel. It can only turn beta features off. Tests that use it
/// run one at a time (the GTK harness runs its cases in turn on the main
/// thread).
#[doc(hidden)]
pub struct StableForTests(());

impl StableForTests {
    pub fn start() -> StableForTests {
        STABLE_FOR_TESTS.store(true, Ordering::Relaxed);
        StableForTests(())
    }
}

impl Drop for StableForTests {
    fn drop(&mut self) {
        STABLE_FOR_TESTS.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASES: &str = include_str!("../../shared/beta-features/cases.json");

    /// Every case the Mac's `BetaFeaturesTests` checks too.
    #[test]
    fn beta_and_development_builds_show_beta_features_and_stable_builds_never_do() {
        let cases: serde_json::Value = serde_json::from_str(CASES).unwrap();
        let cases = cases["cases"].as_array().unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let version = case["version"].as_str().unwrap();
            assert_eq!(
                is_beta_version(version),
                case["beta"].as_bool().unwrap(),
                "{version:?}"
            );
        }
    }

    /// The tests' own build is a development build, so it shows them, and
    /// a test can run it as stable.
    #[test]
    fn this_build_is_a_development_build_and_can_be_run_as_stable() {
        assert!(
            agent_relay_node::version().contains("-dev"),
            "{}",
            agent_relay_node::version()
        );
        assert!(enabled());
        let stable = StableForTests::start();
        assert!(!enabled());
        drop(stable);
        assert!(enabled());
    }
}
