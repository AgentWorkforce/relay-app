//! Which OpenCode configuration files Agent Relay edits, and with which
//! OpenCode version's adapter.
use super::*;
use providers::{Provider, ProviderFile};

impl Installer {
    pub(super) fn opencode_files(&self) -> Result<Vec<ProviderFile>, String> {
        let paths = &self.native.locations.opencode;
        let primary = paths
            .iter()
            .rev()
            .find(|path| path.exists())
            .or_else(|| paths.first())
            .ok_or("Missing OpenCode configuration location")?;
        let major = self
            .native
            .versions
            .opencode(&self.native.executables.all());
        let mut files = Vec::new();
        for path in std::iter::once(primary).chain(
            paths
                .iter()
                .filter(|path| *path != primary && path.exists()),
        ) {
            // OpenCode's configuration files are global: every installed
            // OpenCode reads all of them, so the version Agent Relay detects
            // decides every file. Without a version, each file's own layout
            // decides (an `mcp.servers` list or OpenCode 2's `mcp.timeout`).
            // Either way nothing of the person's is moved or removed: only
            // Agent Relay's own entry is placed (see `providers`).
            let v2 = major.map(|major| major >= 2).unwrap_or_else(|| {
                fs::read_to_string(path)
                    .ok()
                    .is_some_and(|text| providers::opencode_2_layout(&text))
            });
            files.push(
                ProviderFile::new(
                    if v2 {
                        Provider::OpenCodeV2
                    } else {
                        Provider::OpenCodeV1
                    },
                    path.clone(),
                )
                .with_copilot_helper(self.cursor_helper()),
            );
        }
        Ok(files)
    }
}
