//! Where this build's history collectors keep their state.

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{cloud, home};

/// This build's collector root under [`home`]. The core passes its data
/// directory in `AGENT_RELAY_APP_DATA_DIR`; a relative value is ignored.
pub(super) fn root() -> Result<PathBuf> {
    Ok(root_in(&home()?))
}

pub(super) fn root_in(home: &Path) -> PathBuf {
    let data = std::env::var_os(cloud::APP_DATA_DIR_VARIABLE)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute());
    crate::history::sources::collector_root(home, data.as_deref(), agent_relay_node::VERSION)
}
