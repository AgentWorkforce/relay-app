//! Native MCP installation and removal for credential-backed providers.
use super::*;

impl Installer {
    pub(in crate::mcp_settings) fn install_native(
        &self,
        binding: &Binding,
        selected: &[String],
    ) -> Vec<String> {
        if !self.native_binding_matches(Some(binding)) {
            self.clear_provider_credentials();
        }
        self.note_copilot_selection(selected);
        let mut warnings = Vec::new();
        for id in selected.iter().filter(|id| Self::credential_provider(id)) {
            let result=self.hosted(id,Some(binding)).ok_or_else(||"Agent Relay could not authorize this provider. Check the connection and try again.".to_string())
                .and_then(|config|self.write_native(id,&config));
            if let Err(error) = result {
                self.failures
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(id.clone(), error.clone());
                warnings.push(format!("{id}: {error}"));
            }
        }
        warnings
    }

    /// Complete Antigravity's file setup before an explicit Add or provider
    /// choice returns. The general refresh still retries when its grant is
    /// not ready yet; an available grant must not leave a new chat racing a
    /// later background pass to find `join_relay`.
    pub(in crate::mcp_settings) fn install_antigravity_now(&self, binding: &Binding) {
        let Some(config) = self.hosted(antigravity::ID, Some(binding)) else {
            return;
        };
        if let Err(error) = self.write_native(antigravity::ID, &config) {
            self.failures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(antigravity::ID.into(), error);
        }
    }

    fn write_native(&self, id: &str, config: &HostedConfig) -> Result<(), String> {
        if id == "copilot" {
            return self.write_copilot(config);
        }
        if id == "pi" {
            self.validate_pi_scope()?;
            return providers::pi::install(
                &self.native.locations.pi,
                &self.pi_credentials_path(),
                config,
            );
        }
        let files = self.native_files(id)?;
        if id == "aside" {
            return install_every(&files, config);
        }
        // Validate every effective file before making any edits. Legacy entries
        // in higher-precedence files must not override the installed credential.
        files
            .first()
            .ok_or("Provider configuration location is unavailable")?
            .validate_install(config)?;
        for file in &files {
            file.inspect(Some(config))?;
        }
        if id == "grok" {
            providers::token_file::install(config)?;
        }
        for file in files.iter().skip(1) {
            file.remove(Some(&config.endpoint))?;
        }
        files
            .first()
            .ok_or("Provider configuration location is unavailable")?
            .install(config)
    }

    pub(in crate::mcp_settings) fn remove_native(
        &self,
        id: &str,
        endpoint: Option<&str>,
    ) -> Result<(), String> {
        if id == "pi" {
            self.validate_pi_scope()?;
            return providers::pi::remove(
                &self.native.locations.pi,
                &self.pi_credentials_path(),
                endpoint,
            );
        }
        let files = self.native_files(id)?;
        for file in &files {
            file.inspect(None)?;
        }
        for file in files {
            file.remove(endpoint)?;
        }
        if id == "grok" {
            providers::token_file::remove(&self.grok_credentials_path())?;
        }
        Ok(())
    }
}

/// Aside keeps one settings file per account and reads each only for its
/// own account, so every file gets the server. Validate all before writing any.
fn install_every(files: &[ProviderFile], config: &HostedConfig) -> Result<(), String> {
    if files.is_empty() {
        return Err("Open Aside and sign in once, then connect it again.".into());
    }
    for file in files {
        file.validate_install(config)?;
        file.inspect(Some(config))?;
    }
    files.iter().try_for_each(|file| file.install(config))
}
