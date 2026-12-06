//! The periodic publish gap: `capture.locked.periodic_publish_seconds`, the
//! least time between two collector delivery passes when the first ended
//! caught up. Cloud serves it only here, in the locked tier of the v2
//! document, never in the v1 capture policy's settings, so it does not move
//! the capture revision.
//!
//! The collector runs apart from the desktop, so it reads the cache file
//! the desktop's reads keep, afresh after each pass: a change applies from
//! the next pass. Values outside 1..=3600 never reach the cache (the
//! allowlist drops them, logged by name), and are off here too.
//!
//! The client applies any locked value it is served, whatever the
//! workspace. Control is the only gate for which workspaces get one: it
//! serves the value only for the designated internal workspace, so every
//! other organization never has it and keeps today's pacing.

use super::{load, Key, WorkspacePolicy, FILE};
use std::path::Path;
use std::time::Duration;

/// The gap the policy cached in `app_data_dir` locks for `workspace_id`;
/// `None` (off, today's pacing) when signed out, with nothing cached, with
/// the key absent, or when the cache cannot be read.
pub fn periodic_publish(app_data_dir: &Path, workspace_id: &str) -> Option<Duration> {
    if workspace_id.is_empty() {
        return None;
    }
    // Problems are logged where the desktop reads the cache, not per pass.
    let (saved, _problems) = load(&app_data_dir.join(FILE));
    periodic_publish_of(&saved.workspaces.get(workspace_id)?.policy)
}

/// The gap `policy` locks: an integer from 1 to
/// [`MAX_PERIODIC_PUBLISH_SECONDS`](super::keys::MAX_PERIODIC_PUBLISH_SECONDS)
/// seconds; anything else is off. A default is never applied: the key is
/// locked only.
pub fn periodic_publish_of(policy: &WorkspacePolicy) -> Option<Duration> {
    let seconds = policy.locked(Key::PeriodicPublishSeconds)?.as_u64()?;
    (1..=super::keys::MAX_PERIODIC_PUBLISH_SECONDS)
        .contains(&seconds)
        .then(|| Duration::from_secs(seconds))
}
