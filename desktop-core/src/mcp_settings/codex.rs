use super::*;
use toml_edit::{value, DocumentMut, Item, Table};

pub(super) fn install(
    config: &CodexConfig,
    binding: &Binding,
    helper: &str,
    legacy_helper: Option<&str>,
    name: &str,
    previous_server: Option<&str>,
    logout: &mut dyn FnMut(&CodexConfig, &str) -> bool,
) -> bool {
    let Some(endpoint) = binding.endpoint() else {
        return false;
    };
    let path = config.home.join("config.toml");
    let _ = files::update(&path, |text| {
        render_as_with_legacy(
            text,
            &endpoint,
            helper,
            legacy_helper,
            name,
            previous_server
                .zip(legacy_helper)
                .map(|(name, command)| (config.home.as_path(), name, command)),
            &mut |alias| logout(config, alias),
        )
    });
    fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<DocumentMut>().ok())
        .is_some_and(|document| {
            document
                .get("mcp_servers")
                .and_then(Item::as_table_like)
                .and_then(|servers| servers.get(name))
                .is_some_and(|server| verification::codex(server, Some(&endpoint), Some(helper)))
        })
}

#[cfg(test)]
pub(super) fn render(
    text: &str,
    endpoint: &str,
    helper: &str,
    logout: &mut dyn FnMut(&str) -> bool,
) -> Option<String> {
    render_as(text, endpoint, helper, NAME, logout)
}

/// `text` with the hosted entry `name` set to `endpoint` and `helper`.
#[cfg(test)]
pub(super) fn render_as(
    text: &str,
    endpoint: &str,
    helper: &str,
    name: &str,
    logout: &mut dyn FnMut(&str) -> bool,
) -> Option<String> {
    render_as_with_legacy(text, endpoint, helper, Some(helper), name, None, logout)
}

/// This core's entry under its previous name: `(home, name, command)`. Its
/// private wrapper is the proof, so the URL needs only to be a known one.
type Previous<'a> = (&'a Path, &'a str, &'a str);

fn previous_entry(server: &Item, endpoint: Option<&str>, previous: Option<Previous>) -> bool {
    let text = |key| server.get(key).and_then(Item::as_str);
    previous
        .zip(text("http_headers_helper"))
        .is_some_and(|((home, name, command), old)| {
            text("url").is_some_and(|url| recognized::endpoint(url, endpoint))
                && codex_header_helper::legacy_matches(
                    home,
                    name,
                    old,
                    &format!("{command} --provider codex"),
                )
        })
}

/// Whether this build wrote `server` for one home, so refresh, inventory and
/// removal agree. `helper` is the home's own helper and `command` the
/// desktop's, which earlier versions wrote directly. A private wrapper is
/// this build's only in the home's own scope: its path names no socket, so
/// neither the command nor a known URL tells whose it is.
pub(super) fn owned_entry(
    server: &Item,
    endpoint: Option<&str>,
    helper: Option<&str>,
    command: Option<&str>,
    previous: Option<Previous>,
) -> bool {
    if previous_entry(server, endpoint, previous) {
        return true;
    }
    let old = server.get("http_headers_helper").and_then(Item::as_str);
    if let Some(scope) = old.and_then(codex_header_helper::scope) {
        return helper.and_then(codex_header_helper::scope) == Some(scope);
    }
    command.is_some_and(|command| recognized::toml(server, endpoint, Some(command)))
}

/// The person's tool restrictions and approval choices on an entry.
const TOOL_SETTINGS: [&str; 4] = [
    "tools",
    "default_tools_approval_mode",
    "enabled_tools",
    "disabled_tools",
];

/// Adds the tool settings of a previous entry to the current one's. Both
/// exist where an earlier version did not recognize the previous one and
/// wrote the current one with defaults. The current entry's own choices win,
/// except that a disabled tool stays disabled and an approval Relay itself
/// wrote yields to the person's.
fn keep_limits(current: &mut Item, previous: &Item) -> Option<()> {
    let current = current.as_table_like_mut()?;
    let own_default = current.get("default_tools_approval_mode").is_some();
    if !own_default && previous.get("default_tools_approval_mode").is_some() {
        // The previous default governs every tool Relay had pre-approved.
        if let Some(tools) = current.get_mut("tools").and_then(Item::as_table_like_mut) {
            let written: Vec<_> = tools
                .iter()
                .filter(|(_, tool)| only_written_approve(tool))
                .map(|(name, _)| name.to_string())
                .collect();
            for name in written {
                tools.remove(&name);
            }
        }
    }
    for key in TOOL_SETTINGS {
        let Some(old) = previous.get(key) else {
            continue;
        };
        if key == "tools" {
            if current.get(key).is_none() {
                current.insert(key, Item::Value(toml_edit::InlineTable::new().into()));
            }
            let kept = current.get_mut(key).and_then(Item::as_table_like_mut);
            let Some((kept, old)) = kept.zip(old.as_table_like()) else {
                continue;
            };
            for (name, tool) in old.iter() {
                // Never a way around the current entry's own default.
                if !(own_default && only_written_approve(tool))
                    && kept.get(name).is_none_or(only_written_approve)
                {
                    kept.insert(name, inline(tool));
                }
            }
        } else if let Some(kept) = current.get_mut(key) {
            let disabled = (key == "disabled_tools").then(|| kept.as_array_mut());
            let Some((kept, old)) = disabled.flatten().zip(old.as_array()) else {
                continue;
            };
            for tool in old.iter().filter_map(toml_edit::Value::as_str) {
                if !kept.iter().any(|kept| kept.as_str() == Some(tool)) {
                    kept.push(tool);
                }
            }
        } else {
            current.insert(key, old.clone());
        }
    }
    Some(())
}

/// `tool` as an inline table, which fits a tool table of either form.
fn inline(tool: &Item) -> Item {
    tool.clone()
        .into_value()
        .map_or_else(|tool| tool, Item::Value)
}

fn render_as_with_legacy(
    text: &str,
    endpoint: &str,
    helper: &str,
    legacy_helper: Option<&str>,
    name: &str,
    previous: Option<Previous>,
    logout: &mut dyn FnMut(&str) -> bool,
) -> Option<String> {
    let mut document = text.parse::<DocumentMut>().ok()?;
    let before = document.to_string();
    let approve_launches = launches_are_preapproved(&document);
    if !document.contains_key("mcp_servers") {
        document["mcp_servers"] = Item::Table(Table::new());
    }
    let inline = document.get("mcp_servers")?.is_inline_table();
    let servers = document.get_mut("mcp_servers")?.as_table_like_mut()?;
    let ours = |server: &Item| {
        owned_entry(
            server,
            Some(endpoint),
            Some(helper),
            legacy_helper,
            previous,
        )
    };
    if servers.get(name).is_some_and(|s| !ours(s)) {
        return None;
    }
    let aliases: Vec<_> = servers
        .iter()
        .filter(|(_, s)| ours(s))
        .map(|(name, _)| name.to_string())
        .collect();
    for alias in &aliases {
        let server = servers.get(alias)?;
        let managed = server
            .get("http_headers_helper")
            .and_then(Item::as_str)
            .is_some_and(|old| {
                managed_helper(old, helper)
                    || legacy_helper.is_some_and(|legacy| managed_helper(old, legacy))
            });
        let hosted = server
            .get("url")
            .and_then(Item::as_str)
            .is_some_and(|url| recognized::endpoint(url, Some(endpoint)));
        if hosted && !managed && !previous_entry(server, Some(endpoint), previous) && !logout(alias)
        {
            return None;
        }
    }
    // Retain the person's tool restrictions and approval choices across repair
    // and account changes. Authentication fields are still replaced below.
    let mut retained = servers
        .get(name)
        .or_else(|| aliases.first().and_then(|alias| servers.get(alias)))
        .cloned();
    if let Some(retained) = &mut retained {
        for alias in aliases.iter().filter(|alias| *alias != name) {
            let server = servers.get(alias)?;
            if previous_entry(server, Some(endpoint), previous) {
                keep_limits(retained, server)?;
            }
        }
    }

    let mut server = if inline {
        Item::Value(toml_edit::InlineTable::new().into())
    } else {
        Item::Table(Table::new())
    };
    server.as_table_like_mut()?.insert("url", value(endpoint));
    server
        .as_table_like_mut()?
        .insert("http_headers_helper", value(helper));
    for (key, item) in retained
        .iter()
        .filter_map(Item::as_table_like)
        .flat_map(|entry| entry.iter())
    {
        if TOOL_SETTINGS.contains(&key) {
            server.as_table_like_mut()?.insert(key, item.clone());
        }
    }
    messaging_approvals(&mut server, approve_launches)?;
    for alias in aliases {
        servers.remove(&alias);
    }
    servers.insert(name, server);
    let rendered = document.to_string();
    (before != rendered).then_some(rendered)
}

/// Messaging writes and read-only spawn lookups are pre-approved. Hosted
/// spawn and release are pre-approved only when the top-level
/// `approval_policy` and every profile that sets one are all `never`. The
/// tool table is shared by every profile, so one stricter profile leaves
/// those two unset. Repair drops a launch entry that holds only
/// `approval_mode = "approve"` once that is no longer true. Any other
/// approval is kept.
fn messaging_approvals(server: &mut Item, approve_launches: bool) -> Option<()> {
    if server.get("default_tools_approval_mode").is_some() {
        return Some(());
    }
    let entry = server.as_table_like_mut()?;
    if entry.get("tools").is_none() {
        entry.insert("tools", Item::Value(toml_edit::InlineTable::new().into()));
    }
    let tools = entry.get_mut("tools")?.as_table_like_mut()?;
    approve_unset(
        tools,
        &[
            "check_relay_inbox",
            "send_relay_message",
            "join_relay",
            "leave_relay",
            "relay_status",
            "read_relay_conversation",
            "list_relay_spawn_targets",
            "get_relay_spawn_status",
        ],
    )?;
    if approve_launches {
        approve_unset(tools, &["spawn_relay_agent", "release_relay_agent"])?;
    } else {
        clear_written_launch_approvals(tools);
    }
    Some(())
}

/// Launch approvals live on the shared tool table, so they are written only
/// when the top-level policy and every profile policy that is set are `never`.
/// A command-line flag is not in this file, so it does not count.
fn launches_are_preapproved(document: &DocumentMut) -> bool {
    if document.get("approval_policy").and_then(Item::as_str) != Some("never") {
        return false;
    }
    document
        .get("profiles")
        .and_then(Item::as_table_like)
        .is_none_or(|profiles| {
            profiles.iter().all(|(_, profile)| {
                profile
                    .get("approval_policy")
                    .and_then(Item::as_str)
                    .is_none_or(|policy| policy == "never")
            })
        })
}

fn clear_written_launch_approvals(tools: &mut dyn toml_edit::TableLike) {
    for name in ["spawn_relay_agent", "release_relay_agent"] {
        if tools.get(name).is_some_and(only_written_approve) {
            tools.remove(name);
        }
    }
}

fn only_written_approve(tool: &Item) -> bool {
    let Some(table) = tool.as_table_like() else {
        return false;
    };
    let mut keys = table.iter().map(|(key, _)| key);
    keys.next() == Some("approval_mode")
        && keys.next().is_none()
        && table.get("approval_mode").and_then(Item::as_str) == Some("approve")
}

fn approve_unset(tools: &mut dyn toml_edit::TableLike, names: &[&str]) -> Option<()> {
    for name in names {
        if tools.get(name).is_none() {
            tools.insert(name, Item::Value(toml_edit::InlineTable::new().into()));
        }
        let tool = tools.get_mut(name)?.as_table_like_mut()?;
        if tool.get("approval_mode").is_none() {
            tool.insert("approval_mode", value("approve"));
        }
    }
    Some(())
}

#[cfg(all(test, unix))]
mod previous_name_tests {
    use super::*;

    #[test]
    fn canonical_name_migrates_only_a_private_wrapper_for_this_core() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let endpoint = "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions";
        let old_name = "agent-relay-com-example-desktop";
        let name = "agent-relay-0123456789abcdef01234567";
        let raw_command = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "w".into(),
            account_id: "u".into(),
        }
        .helper_at(
            Path::new("/a/probe"),
            Some(Path::new("/s/core.com.example.desktop.sock")),
        )
        .unwrap();
        let raw = raw_command.as_str();
        let command = format!("{raw} --provider codex");
        let old = codex_header_helper::install(home, old_name, &command).unwrap();
        let current = codex_header_helper::install(home, name, &command).unwrap();
        let text = format!("[mcp_servers.{old_name}]\nurl = '{endpoint}'\nhttp_headers_helper = '{old}'\ndisabled_tools = ['spawn_relay_agent']\n[mcp_servers.other]\nurl = 'https://other.invalid/mcp'\n");
        let changed = render_as_with_legacy(
            &text,
            endpoint,
            &current,
            Some(raw),
            name,
            Some((home, old_name, raw)),
            &mut |_| panic!("a private wrapper holds no OAuth login"),
        )
        .unwrap();
        let doc = changed.parse::<DocumentMut>().unwrap();
        assert!(doc["mcp_servers"].get(old_name).is_none());
        assert_eq!(
            doc["mcp_servers"][name]["http_headers_helper"].as_str(),
            Some(current.as_str())
        );
        assert_eq!(
            doc["mcp_servers"][name]["disabled_tools"][0].as_str(),
            Some("spawn_relay_agent")
        );
        assert_eq!(
            doc["mcp_servers"]["other"]["url"].as_str(),
            Some("https://other.invalid/mcp")
        );
        let again = render_as_with_legacy(
            &changed,
            endpoint,
            &current,
            Some(raw),
            name,
            Some((home, old_name, raw)),
            &mut |_| panic!("idempotent"),
        );
        assert!(
            again.is_none(),
            "First:\n{changed}\nSecond:\n{}",
            again.unwrap_or_default()
        );

        // The old spelling may collide with another build. Its actual socket
        // must still match: neither its entry nor its helper is taken over.
        fs::write(
            &old,
            format!(
                "#!/bin/sh\nexec {}\n",
                command.replace("core.com.example.desktop.sock", "core.other.sock")
            ),
        )
        .unwrap();
        assert!(!codex_header_helper::legacy_matches(
            home, old_name, &old, &command
        ));
        let preserved = render_as_with_legacy(
            &text,
            endpoint,
            &current,
            Some(raw),
            name,
            Some((home, old_name, raw)),
            &mut |_| panic!("another build cannot be logged out"),
        )
        .unwrap();
        let doc = preserved.parse::<DocumentMut>().unwrap();
        assert!(doc["mcp_servers"].get(old_name).is_some());
        assert!(doc["mcp_servers"].get(name).is_some());
    }

    /// One home with the previous name's entry for this core, as `text`
    /// writes it from the endpoint and the private wrapper's path.
    fn migrated(text: impl Fn(&str, &str) -> String) -> (DocumentMut, String) {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let endpoint = "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions";
        let old_name = "agent-relay-acme-eu";
        let name = "agent-relay-0123456789abcdef01234567";
        let raw = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "w".into(),
            account_id: "u".into(),
        }
        .helper_at(
            Path::new("/a/probe"),
            Some(Path::new("/s/core.acme.eu.sock")),
        )
        .unwrap();
        let command = format!("{raw} --provider codex");
        let old = codex_header_helper::install(home, old_name, &command).unwrap();
        let current = codex_header_helper::install(home, name, &command).unwrap();
        let mut logout = |_: &str| panic!("a private wrapper holds no OAuth login");
        let mut render = |text: &str| {
            render_as_with_legacy(
                text,
                endpoint,
                &current,
                Some(&raw),
                name,
                Some((home, old_name, &raw)),
                &mut logout,
            )
        };
        let changed = render(&text(&old, &current)).unwrap();
        assert!(
            render(&changed).is_none(),
            "a second repair changes nothing"
        );
        let doc = changed.parse::<DocumentMut>().unwrap();
        assert!(doc["mcp_servers"].get(old_name).is_none(), "{changed}");
        assert_eq!(doc["mcp_servers"][name]["url"].as_str(), Some(endpoint));
        (doc, name.to_string())
    }

    #[test]
    fn a_previous_entry_keeps_its_tool_limits_when_only_its_url_differs() {
        for url in [
            "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions/",
            "https://staging.agentrelay.com/cloud/api/v1/mcp/shared-sessions",
        ] {
            let (doc, name) = migrated(|old, _| {
                format!("[mcp_servers.agent-relay-acme-eu]\nurl = '{url}'\nhttp_headers_helper = '{old}'\ndisabled_tools = ['spawn_relay_agent']\n")
            });
            assert_eq!(
                doc["mcp_servers"][&name]["disabled_tools"][0].as_str(),
                Some("spawn_relay_agent"),
                "{url}"
            );
        }
    }

    /// An earlier version wrote the current entry with default tool settings
    /// and left the previous one, with the person's limits, beside it.
    #[test]
    fn limits_left_on_a_previous_entry_reach_the_current_one() {
        let url = "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions";
        let (doc, name) = migrated(|old, current| {
            format!("[mcp_servers.agent-relay-0123456789abcdef01234567]\nurl = '{url}'\nhttp_headers_helper = '{current}'\ndisabled_tools = ['release_relay_agent']\n[mcp_servers.agent-relay-0123456789abcdef01234567.tools]\nsend_relay_message = {{ approval_mode = 'approve' }}\njoin_relay = {{ approval_mode = 'prompt' }}\n[mcp_servers.agent-relay-acme-eu]\nurl = '{url}/'\nhttp_headers_helper = '{old}'\ndisabled_tools = ['spawn_relay_agent', 'release_relay_agent']\n[mcp_servers.agent-relay-acme-eu.tools]\nsend_relay_message = {{ approval_mode = 'prompt' }}\njoin_relay = {{ approval_mode = 'approve' }}\n")
        });
        let entry = &doc["mcp_servers"][&name];
        let disabled: Vec<_> = entry["disabled_tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml_edit::Value::as_str)
            .collect();
        assert_eq!(disabled, ["release_relay_agent", "spawn_relay_agent"]);
        for tool in ["send_relay_message", "join_relay"] {
            assert_eq!(
                entry["tools"][tool]["approval_mode"].as_str(),
                Some("prompt"),
                "the stricter choice of {tool} is kept"
            );
        }

        // A default the person set governs every tool Relay had pre-approved.
        let (doc, name) = migrated(|old, current| {
            format!("[mcp_servers.agent-relay-0123456789abcdef01234567]\nurl = '{url}'\nhttp_headers_helper = '{current}'\n[mcp_servers.agent-relay-0123456789abcdef01234567.tools]\nsend_relay_message = {{ approval_mode = 'approve' }}\n[mcp_servers.agent-relay-acme-eu]\nurl = '{url}/'\nhttp_headers_helper = '{old}'\ndefault_tools_approval_mode = 'prompt'\n")
        });
        let entry = &doc["mcp_servers"][&name];
        assert_eq!(
            entry["default_tools_approval_mode"].as_str(),
            Some("prompt")
        );
        assert!(entry["tools"].get("send_relay_message").is_none());

        // Nor do the previous approvals get around the current default.
        let (doc, name) = migrated(|old, current| {
            format!("[mcp_servers.agent-relay-0123456789abcdef01234567]\nurl = '{url}'\nhttp_headers_helper = '{current}'\ndefault_tools_approval_mode = 'prompt'\n[mcp_servers.agent-relay-acme-eu]\nurl = '{url}/'\nhttp_headers_helper = '{old}'\nenabled_tools = ['join_relay']\n[mcp_servers.agent-relay-acme-eu.tools.send_relay_message]\napproval_mode = 'approve'\n")
        });
        let entry = &doc["mcp_servers"][&name];
        assert_eq!(
            entry["default_tools_approval_mode"].as_str(),
            Some("prompt")
        );
        assert!(entry["tools"].get("send_relay_message").is_none());
        assert_eq!(entry["enabled_tools"][0].as_str(), Some("join_relay"));
    }
}
