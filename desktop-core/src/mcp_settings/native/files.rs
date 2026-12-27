//! The configuration files each provider reads, the effective one first.

use super::super::*;
use super::providers::{Provider, ProviderFile};

impl Installer {
    pub(in crate::mcp_settings) fn native_files(
        &self,
        id: &str,
    ) -> Result<Vec<ProviderFile>, String> {
        let locations = &self.native.locations;
        let file = |kind, path: &PathBuf| ProviderFile::new(kind, path.clone());
        let files = match id {
            "antigravity" => vec![file(Provider::Antigravity, &locations.antigravity)
                .with_copilot_helper(self.cursor_helper())],
            "cursor" => vec![self.cursor_file()],
            "copilot" => self.copilot_files(),
            "grok" => vec![file(Provider::Grok, &locations.grok)],
            "muse" => vec![file(Provider::Muse, &locations.muse)],
            "openclaw" => vec![file(Provider::OpenClaw, &locations.openclaw)],
            "hermes" => vec![file(Provider::Hermes, &locations.hermes)],
            "droid" => vec![file(Provider::Droid, &locations.droid)],
            "opencode" => self.opencode_files()?,
            "devin" => {
                let modern = self
                    .native
                    .versions
                    .devin(&self.native.executables.all())
                    .unwrap_or_else(|| {
                        locations.devin.exists() || !locations.devin_legacy.exists()
                    });
                let (primary, other) = if modern {
                    (&locations.devin, &locations.devin_legacy)
                } else {
                    (&locations.devin_legacy, &locations.devin)
                };
                let mut files = vec![file(Provider::Devin, primary)];
                if other.exists() {
                    files.push(file(Provider::Devin, other));
                }
                files
            }
            _ => Vec::new(),
        };
        if self.helper.development_scope()
            && files.iter().any(|file| {
                !file
                    .path
                    .parent()
                    .is_some_and(|parent| development::safe_directory(&self.home, parent))
            })
        {
            return Err("Development provider configuration is outside its private profile".into());
        }
        Ok(files)
    }

    fn opencode_files(&self) -> Result<Vec<ProviderFile>, String> {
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
            let existing = fs::read_to_string(path)
                .ok()
                .and_then(|text| json5::from_str::<Value>(&text).ok());
            let v2 = major.map(|major| major >= 2).unwrap_or_else(|| {
                existing
                    .as_ref()
                    .is_some_and(|value| value["mcp"].get("servers").is_some())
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
