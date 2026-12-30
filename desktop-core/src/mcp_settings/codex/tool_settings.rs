//! The person's tool restrictions and approval choices, kept when their
//! Codex entry is repaired or moves from its previous name.
use super::*;

/// The person's tool restrictions and approval choices on an entry.
pub(super) const TOOL_SETTINGS: [&str; 4] = [
    "tools",
    "default_tools_approval_mode",
    "enabled_tools",
    "disabled_tools",
];

/// The tool settings to write for `name`: its own entry's, or the first
/// alias's when it has none yet, with those of each previous entry added.
pub(super) fn retained_settings(
    servers: &dyn toml_edit::TableLike,
    name: &str,
    aliases: &[String],
    previous: impl Fn(&Item) -> bool,
) -> Option<Item> {
    let mut retained = servers
        .get(name)
        .or_else(|| servers.get(aliases.first()?))?
        .clone();
    for alias in aliases.iter().filter(|alias| *alias != name) {
        if let Some(server) = servers.get(alias).filter(|server| previous(server)) {
            keep_limits(&mut retained, server);
        }
    }
    Some(retained)
}

/// Adds the tool settings of a previous entry to the current one's. Both
/// exist where an earlier version did not recognize the previous one and
/// wrote the current one with defaults. The current entry's own choices win,
/// except that a disabled tool stays disabled and an approval Relay itself
/// wrote yields to the person's.
fn keep_limits(current: &mut Item, previous: &Item) {
    let Some(current) = current.as_table_like_mut() else {
        return;
    };
    let default = "default_tools_approval_mode";
    let own_default = current.get(default).is_some();
    if let Some(old) = previous.get(default).filter(|_| !own_default) {
        // It governs every tool Relay had pre-approved.
        drop_written_approvals(current);
        current.insert(default, old.clone());
    }
    if let Some(old) = previous.get("tools").and_then(Item::as_table_like) {
        keep_approvals(current, old, own_default);
    }
    keep_disabled(current, previous);
    if let Some(old) = previous.get("enabled_tools") {
        if current.get("enabled_tools").is_none() {
            current.insert("enabled_tools", old.clone());
        }
    }
}

fn drop_written_approvals(entry: &mut dyn toml_edit::TableLike) {
    let Some(tools) = entry.get_mut("tools").and_then(Item::as_table_like_mut) else {
        return;
    };
    let written: Vec<_> = tools
        .iter()
        .filter(|(_, tool)| only_written_approve(tool))
        .map(|(name, _)| name.to_string())
        .collect();
    for name in written {
        tools.remove(&name);
    }
}

/// A plain approval is never a way around the current entry's `own_default`.
fn keep_approvals(
    current: &mut dyn toml_edit::TableLike,
    old: &dyn toml_edit::TableLike,
    own_default: bool,
) {
    if current.get("tools").is_none() {
        current.insert("tools", Item::Value(toml_edit::InlineTable::new().into()));
    }
    let Some(kept) = current.get_mut("tools").and_then(Item::as_table_like_mut) else {
        return;
    };
    for (name, tool) in old.iter() {
        let around_default = own_default && only_written_approve(tool);
        if !around_default && kept.get(name).is_none_or(only_written_approve) {
            kept.insert(name, inline(tool));
        }
    }
}

fn keep_disabled(current: &mut dyn toml_edit::TableLike, previous: &Item) {
    let Some(old) = previous.get("disabled_tools") else {
        return;
    };
    let Some(kept) = current.get_mut("disabled_tools") else {
        current.insert("disabled_tools", old.clone());
        return;
    };
    let Some((kept, old)) = kept.as_array_mut().zip(old.as_array()) else {
        return;
    };
    for tool in old.iter().filter_map(toml_edit::Value::as_str) {
        if !kept.iter().any(|kept| kept.as_str() == Some(tool)) {
            kept.push(tool);
        }
    }
}

/// `tool` as an inline table, which fits a tool table of either form.
fn inline(tool: &Item) -> Item {
    tool.clone()
        .into_value()
        .map_or_else(|tool| tool, Item::Value)
}
