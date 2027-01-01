//! Relay's hosted MCP entry in every Codex home the core watches, not only
//! the default one: each shared home gets the entry and its own header
//! helper; a home that is not shared gets nothing, and an entry left there
//! from when it was shared is taken out. A development profile has only its
//! own home. A home seen only as a running Codex's `CODEX_HOME` is a hint,
//! never a place to write (as the core's `install_homes`).
use super::*;
use agent_relay_node::relay::codex_dirs::{CodexHomes, Origin};
use toml_edit::{DocumentMut, Item};

/// One Codex home Relay may configure.
pub(super) struct CodexHome {
    pub(super) config: CodexConfig,
    pub(super) shared: bool,
}

impl Installer {
    /// Watch these Codex homes (`LocalConfig::codex_homes`) rather than
    /// the default home and the `.codex-<name>` homes beside it.
    pub fn with_codex_homes(mut self, homes: CodexHomes) -> Self {
        self.codex_homes = homes;
        self
    }

    /// Every Codex home Relay may configure, the default first.
    pub(super) fn codex_targets(&self) -> Vec<CodexHome> {
        if self.helper.development_scope() {
            return vec![CodexHome {
                config: self.codex.clone(),
                shared: true,
            }];
        }
        let shared = self.codex_homes.shared_configs(&self.codex);
        self.codex_homes
            .watched(&self.codex.home)
            .into_iter()
            .filter(|dir| dir.origin != Origin::Running)
            .map(
                |dir| match shared.iter().find(|(path, _)| *path == dir.path) {
                    Some((_, config)) => CodexHome {
                        config: config.clone(),
                        shared: true,
                    },
                    None => CodexHome {
                        // The default home's configuration, which carries
                        // Codex's command line, with this home's paths.
                        config: {
                            let mut config = self.codex.clone();
                            config.home = dir.path.clone();
                            config.sqlite_home = dir.path.clone();
                            config.ipc_socket = dir.path.join("ipc/ipc.sock");
                            config
                        },
                        shared: false,
                    },
                },
            )
            .collect()
    }

    /// Installs the hosted entry in each shared home and takes it out of
    /// each home that is not shared. One warning however many homes fail.
    pub(super) fn install_codex_homes(
        &self,
        binding: &Binding,
        helper: &str,
        logout: &mut dyn FnMut(&CodexConfig, &str) -> bool,
    ) -> Option<String> {
        let credential_helper = format!("{helper} --provider codex");
        let endpoint = binding.endpoint();
        let mut failed = false;
        for target in self.codex_targets() {
            if !target.shared {
                self.remove_codex_from(&target.config, endpoint.as_deref(), Some(helper));
                continue;
            }
            let command = codex_header_helper::install(
                &target.config.home,
                self.helper.server(),
                &credential_helper,
            );
            failed |= !command.is_ok_and(|command| {
                codex::install(
                    &target.config,
                    binding,
                    &command,
                    Some(helper),
                    self.helper.server(),
                    self.legacy_mcp_server.as_deref(),
                    logout,
                )
            });
        }
        failed.then(|| "Codex hosted Agent Relay MCP setup could not use your Agent Relay sign-in. Existing configuration was preserved; check the Relay entry and that the installed Codex supports HTTP header helpers and MCP logout.".into())
    }

    fn legacy_codex_entry(
        &self,
        config: &CodexConfig,
        server: &Item,
        endpoint: Option<&str>,
        helper: Option<&str>,
    ) -> bool {
        self.legacy_mcp_server
            .as_deref()
            .zip(helper)
            .is_some_and(|(name, command)| {
                endpoint.is_some()
                    && server.get("url").and_then(Item::as_str) == endpoint
                    && server
                        .get("http_headers_helper")
                        .and_then(Item::as_str)
                        .is_some_and(|old| {
                            codex_header_helper::legacy_matches(
                                &config.home,
                                name,
                                old,
                                &format!("{command} --provider codex"),
                            )
                        })
            })
    }

    /// Whether any Codex home holds a recognized entry, and whether every
    /// shared home holds exactly the expected one.
    pub(super) fn codex_proof(&self, endpoint: Option<&str>, helper: Option<&str>) -> (bool, bool) {
        let targets = self.codex_targets();
        let present = targets
            .iter()
            .any(|target| self.codex_home_proof(&target.config, endpoint, helper).0);
        let configured = self.helper.usable()
            && targets.iter().any(|target| target.shared)
            && targets
                .iter()
                .filter(|target| target.shared)
                .all(|target| self.codex_home_proof(&target.config, endpoint, helper).1);
        (present, configured)
    }

    fn codex_home_proof(
        &self,
        config: &CodexConfig,
        endpoint: Option<&str>,
        helper: Option<&str>,
    ) -> (bool, bool) {
        let expected_helper = helper.and_then(|command| {
            codex_header_helper::expected(
                &config.home,
                self.helper.server(),
                &format!("{command} --provider codex"),
            )
            .ok()
        });
        let legacy_helper = helper;
        let helper = expected_helper.as_deref();
        let present_entry = |server: &Item| {
            if self.legacy_codex_entry(config, server, endpoint, legacy_helper) {
                return true;
            }
            let old = server.get("http_headers_helper").and_then(Item::as_str);
            if old.and_then(codex_header_helper::scope).is_some() {
                recognized::toml(server, endpoint, helper)
            } else {
                legacy_helper.is_some_and(|legacy| recognized::toml(server, endpoint, Some(legacy)))
            }
        };
        let document = fs::read_to_string(config.home.join("config.toml"))
            .ok()
            .and_then(|text| text.parse::<DocumentMut>().ok());
        let entries = document
            .as_ref()
            .and_then(|doc| doc.get("mcp_servers"))
            .and_then(Item::as_table_like);
        let present = entries.is_some_and(|s| s.iter().any(|(_, s)| present_entry(s)));
        let configured = entries.is_some_and(|servers| {
            servers.iter().filter(|(_, s)| present_entry(s)).count() == 1
                && servers
                    .get(self.helper.server())
                    .is_some_and(|server| verification::codex(server, endpoint, helper))
        });
        (present, configured)
    }

    /// Each Codex home's `config.toml`, the default's first.
    pub(super) fn codex_config_paths(&self) -> Vec<PathBuf> {
        self.codex_targets()
            .into_iter()
            .map(|target| target.config.home.join("config.toml"))
            .collect()
    }

    /// Takes Relay's entries out of every Codex home, shared or not.
    pub(super) fn remove_codex(&self, endpoint: Option<&str>, helper: Option<&str>) {
        for target in self.codex_targets() {
            self.remove_codex_from(&target.config, endpoint, helper);
        }
    }

    /// Takes Relay's entries out of one home's `config.toml`, signing each
    /// out of Codex first where Codex holds a login for it. A file with no
    /// entry of Relay's is not written.
    fn remove_codex_from(
        &self,
        config: &CodexConfig,
        endpoint: Option<&str>,
        helper: Option<&str>,
    ) {
        let _ = files::update(&config.home.join("config.toml"), |text| {
            let mut doc = text.parse::<DocumentMut>().ok()?;
            let servers = doc.get_mut("mcp_servers")?.as_table_like_mut()?;
            let aliases: Vec<_> = servers
                .iter()
                .filter(|(_, s)| {
                    recognized::toml(s, endpoint, helper)
                        || self.legacy_codex_entry(config, s, endpoint, helper)
                })
                .map(|(name, _)| name.to_string())
                .collect();
            if aliases.is_empty() {
                return None;
            }
            let own = helper.and_then(|command| {
                codex_header_helper::expected(
                    &config.home,
                    self.helper.server(),
                    &format!("{command} --provider codex"),
                )
                .ok()
            });
            let helpers = [helper, own.as_deref()];
            if !aliases.iter().all(|alias| {
                servers
                    .get(alias)
                    .is_some_and(|server| self.legacy_codex_entry(config, server, endpoint, helper))
                    || clear_codex_auth(config, servers.get(alias), alias, endpoint, &helpers)
            }) {
                return None;
            }
            for alias in aliases {
                servers.remove(&alias);
            }
            Some(doc.to_string())
        });
    }
}

/// Whether the entry `alias` may go without signing it out of Codex first:
/// it runs one of Relay's own helpers (`helpers`: the desktop's command and
/// this home's private wrapper of it), so Codex holds no login for it, or it
/// is not the hosted endpoint. Otherwise `codex mcp logout` runs for it.
fn clear_codex_auth(
    config: &CodexConfig,
    server: Option<&Item>,
    alias: &str,
    endpoint: Option<&str>,
    helpers: &[Option<&str>],
) -> bool {
    let managed = server
        .and_then(|s| s.get("http_headers_helper"))
        .and_then(Item::as_str)
        .is_some_and(|old| {
            helpers
                .iter()
                .flatten()
                .any(|expected| managed_helper(old, expected))
        });
    let hosted = server
        .and_then(|s| s.get("url"))
        .and_then(Item::as_str)
        .is_some_and(|url| recognized::endpoint(url, endpoint));
    managed || !hosted || logout::run(config, alias)
}
