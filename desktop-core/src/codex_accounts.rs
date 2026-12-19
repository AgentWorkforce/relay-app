//! Another Codex account for the person, from Settings ("Add Codex
//! Account…"): a new Codex home (`CODEX_HOME`) beside their default one,
//! named `.codex-<n>`, that Codex's own sign-in (`codex login`) then signs
//! in to.
//!
//! The core watches every `.codex-<n>` home beside the default once it
//! holds a login (`auth.json`) or Codex's state (`state_5.sqlite`), and
//! shares it unless the person turns it off (relay's `codex_dirs`), so the
//! new account needs no further setup.
//!
//! So the account feels like the person's usual Codex, the home links their
//! `AGENTS.md`, `AGENTS.override.md`, `prompts` and `skills` from the
//! default home, where those exist, and starts with a copy of their
//! `config.toml` ([`shared_config`]) without what signs in or is Relay's
//! own. `config.toml` is copied, not linked: Codex and Agent Relay write
//! per-home entries in it (hook trust, Relay's MCP entry), which a link
//! would put in the default home. `hooks.json` and `rules` are per home for
//! the same reason. Nothing here reads, copies or moves a login:
//! `auth.json` is never linked or copied, and each home keeps its own,
//! written by Codex. A refresh token works once, so two homes must never
//! share one.
use crate::claude_accounts::{link_items, make_marked, MARKER};
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item};

/// What the default home shares with each account's home, by link.
pub const SHARED: &[&str] = &["AGENTS.md", "AGENTS.override.md", "prompts", "skills"];

/// Files that hold or name a Codex login, never linked or copied.
pub const LOGIN_FILES: &[&str] = &["auth.json"];

/// What makes a home one the core watches: a login or Codex's state.
const SIGNED_IN: &[&str] = &["auth.json", "state_5.sqlite"];

/// `config.toml` settings that choose or force a login, left out of the
/// copy so the new home can sign in to another account.
const LOGIN_SETTINGS: &[&str] = &[
    "forced_login_method",
    "forced_chatgpt_workspace_id",
    "preferred_auth_method",
];

/// The highest `n` tried for `.codex-<n>`.
const MOST: u32 = 99;

/// Why no home could be made, as Settings shows it.
pub const NOT_MADE: &str =
    "Agent Relay could not make a home for another Codex account beside your Codex home";

/// The home the next account goes in, beside `default` (the person's Codex
/// home): the first `.codex-<n>`, from 2, that is not there, or that Agent
/// Relay made for an account whose sign-in never finished, so an abandoned
/// sign-in is reused rather than leaving a new home each time.
pub fn next_home(default: &Path) -> Option<PathBuf> {
    let parent = default.parent()?;
    (2..=MOST)
        .map(|n| parent.join(format!(".codex-{n}")))
        .find(|home| match std::fs::symlink_metadata(home) {
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            Ok(meta) => meta.is_dir() && unfinished(home),
        })
}

/// Agent Relay made `home` and Codex never signed in to it or ran there:
/// no `auth.json`, no `state_5.sqlite`, and a login Codex would keep in
/// `auth.json`. A home whose `config.toml` keeps logins in the system's
/// credential store is never reused: a login there leaves no file to see.
fn unfinished(home: &Path) -> bool {
    home.join(MARKER).is_file()
        && !SIGNED_IN.iter().any(|name| home.join(name).exists())
        && keeps_login_in_file(home)
}

/// Whether Codex keeps the login for `home` in its `auth.json`: no
/// `cli_auth_credentials_store`, or `"file"`.
fn keeps_login_in_file(home: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(home.join("config.toml")) else {
        return true;
    };
    let Ok(document) = text.parse::<DocumentMut>() else {
        return false;
    };
    match document.get("cli_auth_credentials_store") {
        None => true,
        Some(item) => item.as_str() == Some("file"),
    }
}

/// Makes the home for the next account beside `default`, private to this
/// user, marked as Agent Relay's, linked to the default's shared setup and
/// started with its `config.toml`.
pub fn prepare(default: &Path) -> Result<PathBuf, String> {
    let home = next_home(default).ok_or_else(|| NOT_MADE.to_string())?;
    make_marked(&home, "Made by Agent Relay for another Codex account.\n")
        .map_err(|_| NOT_MADE.to_string())?;
    link_items(default, &home, SHARED);
    copy_config(default, &home);
    Ok(home)
}

/// Writes `home`'s `config.toml` from the default's ([`shared_config`]),
/// owner-only, when `home` has none. One that cannot be read or written is
/// skipped: Codex then starts with its defaults.
fn copy_config(default: &Path, home: &Path) {
    use agent_relay_node::platform::fs as private_fs;
    use std::io::Write;
    let target = home.join("config.toml");
    if std::fs::symlink_metadata(&target).is_ok() {
        return;
    }
    let Some(text) = std::fs::read_to_string(default.join("config.toml"))
        .ok()
        .and_then(|text| shared_config(&text))
    else {
        return;
    };
    let written = private_fs::private(std::fs::OpenOptions::new().write(true).create_new(true))
        .open(&target)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    if written.is_err() {
        let _ = std::fs::remove_file(&target);
    }
}

/// The default home's `config.toml` as a new account's home starts with:
/// the person's settings, without what chooses or forces a login
/// ([`LOGIN_SETTINGS`], also in each profile), model providers' bearer
/// tokens, hook trust (`hooks`, per home) and Relay's own MCP entries,
/// which Agent Relay sets up in each home itself. `None` when it is not
/// TOML.
pub fn shared_config(text: &str) -> Option<String> {
    let mut document = text.parse::<DocumentMut>().ok()?;
    for key in LOGIN_SETTINGS {
        document.remove(key);
    }
    document.remove("hooks");
    if let Some(profiles) = document
        .get_mut("profiles")
        .and_then(Item::as_table_like_mut)
    {
        for (_, profile) in profiles.iter_mut() {
            if let Some(profile) = profile.as_table_like_mut() {
                for key in LOGIN_SETTINGS {
                    profile.remove(key);
                }
            }
        }
    }
    if let Some(providers) = document
        .get_mut("model_providers")
        .and_then(Item::as_table_like_mut)
    {
        for (_, provider) in providers.iter_mut() {
            if let Some(provider) = provider.as_table_like_mut() {
                provider.remove("experimental_bearer_token");
            }
        }
    }
    if let Some(servers) = document
        .get_mut("mcp_servers")
        .and_then(Item::as_table_like_mut)
    {
        let relays: Vec<String> = servers
            .iter()
            .filter(|(_, server)| is_relay_server(server))
            .map(|(name, _)| name.to_string())
            .collect();
        for name in relays {
            servers.remove(&name);
        }
    }
    Some(document.to_string())
}

/// An MCP entry Agent Relay wrote: its header helper is one of Relay's
/// (`<home>/agent-relay-mcp/<server>/headers-<digest>.sh`).
fn is_relay_server(server: &Item) -> bool {
    let Some(helper) = server.get("http_headers_helper").and_then(Item::as_str) else {
        return false;
    };
    let helper = helper.replace('\\', "/");
    helper.rsplit_once('/').is_some_and(|(dir, file)| {
        dir.contains("/agent-relay-mcp/") && file.starts_with("headers-")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_account_goes_in_codex_2_and_the_next_skips_a_used_one() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(&default).unwrap();
        assert_eq!(next_home(&default), Some(root.path().join(".codex-2")));
        // Someone else's folder, or a file, is never reused.
        std::fs::create_dir_all(root.path().join(".codex-2")).unwrap();
        std::fs::write(root.path().join(".codex-3"), "").unwrap();
        assert_eq!(next_home(&default), Some(root.path().join(".codex-4")));
    }

    #[test]
    fn an_unfinished_sign_in_is_reused_and_a_finished_one_is_not() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(&default).unwrap();
        let first = prepare(&default).unwrap();
        assert_eq!(first, root.path().join(".codex-2"));
        assert!(first.join(MARKER).is_file());
        assert_eq!(prepare(&default).unwrap(), first);
        // Codex signed in there: the next account gets a new home.
        std::fs::write(first.join("auth.json"), "{}").unwrap();
        let second = prepare(&default).unwrap();
        assert_eq!(second, root.path().join(".codex-3"));
        // Codex ran there (its state), though its login is elsewhere.
        std::fs::write(second.join("state_5.sqlite"), "").unwrap();
        assert_eq!(prepare(&default).unwrap(), root.path().join(".codex-4"));
    }

    #[test]
    fn a_home_keeping_its_login_in_the_credential_store_is_never_reused() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::write(
            default.join("config.toml"),
            "cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        let first = prepare(&default).unwrap();
        // The login would leave no auth.json to see, so a second account
        // never signs in over the first.
        assert_eq!(prepare(&default).unwrap(), root.path().join(".codex-3"));
        assert!(std::fs::read_to_string(first.join("config.toml"))
            .unwrap()
            .contains("keyring"));
    }

    #[cfg(unix)]
    #[test]
    fn the_home_is_private_links_the_shared_setup_and_never_a_login() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(default.join("skills")).unwrap();
        std::fs::create_dir_all(default.join("rules")).unwrap();
        std::fs::write(default.join("AGENTS.md"), "be brief").unwrap();
        std::fs::write(default.join("auth.json"), "{\"tokens\":{}}").unwrap();
        std::fs::write(default.join("hooks.json"), "{}").unwrap();
        let home = prepare(&default).unwrap();
        let mode = std::fs::metadata(&home).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only this user may open it");
        for name in ["AGENTS.md", "skills"] {
            assert_eq!(
                std::fs::read_link(home.join(name)).unwrap(),
                default.join(name)
            );
        }
        // What the default lacks, and what is per home, is not linked.
        for name in ["prompts", "rules", "hooks.json", "auth.json", "config.toml"] {
            assert!(
                std::fs::symlink_metadata(home.join(name)).is_err(),
                "{name}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_config_copy_is_private_and_left_alone_once_there() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::write(default.join("config.toml"), "model = \"gpt-5\"\n").unwrap();
        let home = prepare(&default).unwrap();
        let copy = home.join("config.toml");
        assert_eq!(
            std::fs::read_to_string(&copy).unwrap(),
            "model = \"gpt-5\"\n"
        );
        assert_eq!(
            std::fs::metadata(&copy).unwrap().permissions().mode() & 0o077,
            0
        );
        std::fs::write(&copy, "model = \"its own\"\n").unwrap();
        prepare(&default).unwrap();
        assert_eq!(
            std::fs::read_to_string(&copy).unwrap(),
            "model = \"its own\"\n"
        );
    }

    #[test]
    fn the_config_copy_keeps_settings_and_drops_logins_hooks_and_relay() {
        let text = r#"
model = "gpt-5"
forced_login_method = "chatgpt"
forced_chatgpt_workspace_id = "ws"
preferred_auth_method = "apikey"
cli_auth_credentials_store = "file"

[projects."/work"]
trust_level = "trusted"

[profiles.fast]
model = "gpt-5-mini"
forced_login_method = "api"

[model_providers.mine]
base_url = "https://example.test"
experimental_bearer_token = "secret"

[mcp_servers.docs]
url = "https://docs.example.test/mcp"

[mcp_servers.agent-relay]
url = "https://relay.example.test/mcp"
http_headers_helper = "/home/me/.codex/agent-relay-mcp/agent-relay/headers-abc.sh"

[hooks.state."/home/me/.codex/hooks.json:stop:0:0"]
trusted_hash = "x"
"#;
        let copy = shared_config(text).unwrap();
        let document = copy.parse::<DocumentMut>().unwrap();
        assert_eq!(document["model"].as_str(), Some("gpt-5"));
        assert_eq!(
            document["cli_auth_credentials_store"].as_str(),
            Some("file")
        );
        assert_eq!(
            document["projects"]["/work"]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(
            document["profiles"]["fast"]["model"].as_str(),
            Some("gpt-5-mini")
        );
        assert!(document["mcp_servers"].get("docs").is_some());
        assert_eq!(
            document["model_providers"]["mine"]["base_url"].as_str(),
            Some("https://example.test")
        );
        for gone in [
            "forced_login_method",
            "forced_chatgpt_workspace_id",
            "preferred_auth_method",
            "hooks",
            "secret",
            "agent-relay-mcp",
        ] {
            assert!(!copy.contains(gone), "{gone} is left out");
        }
    }

    #[test]
    fn a_config_that_is_not_toml_is_not_copied() {
        assert_eq!(shared_config("model = "), None);
    }
}
