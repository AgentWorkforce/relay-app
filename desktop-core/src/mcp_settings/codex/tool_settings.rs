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
/// `None` when two entries cannot be merged without losing a setting.
pub(super) fn retained_settings(
    servers: &dyn toml_edit::TableLike,
    name: &str,
    aliases: &[String],
    previous: impl Fn(&Item) -> bool,
) -> Option<Option<Item>> {
    let base = if servers.contains_key(name) {
        name
    } else if let Some(alias) = aliases.first() {
        alias
    } else {
        return Some(None);
    };
    let mut retained = servers.get(base)?.clone();
    for alias in aliases.iter().filter(|alias| *alias != base) {
        if let Some(server) = servers.get(alias).filter(|server| previous(server)) {
            keep_limits(&mut retained, server)?;
        }
    }
    Some(Some(retained))
}

/// Adds the tool settings of a previous entry to the current one's. Both
/// exist where an earlier version did not recognize the previous one and
/// wrote the current one with defaults. The current entry's own choices win:
/// its default approval and its `enabled_tools` replace the previous ones.
/// But a tool disabled in either stays disabled, and an approval Relay itself
/// writes yields to the person's. `None` when either holds a setting Codex
/// could not read, which a merge would drop.
fn keep_limits(current: &mut Item, previous: &Item) -> Option<()> {
    if !readable(current) || !readable(previous) {
        return None;
    }
    let current = current.as_table_like_mut()?;
    let default = "default_tools_approval_mode";
    let own_default = current
        .get(default)
        .and_then(Item::as_str)
        .map(str::to_owned);
    if let Some(old) = previous.get(default).filter(|_| own_default.is_none()) {
        // It governs every tool Relay had pre-approved.
        drop_written_approvals(current);
        current.insert(default, old.clone());
    }
    if let Some(old) = previous.get("tools").and_then(Item::as_table_like) {
        keep_tools(current, old, own_default.as_deref())?;
    }
    keep_disabled(current, previous);
    if let Some(old) = previous.get("enabled_tools") {
        if !current.contains_key("enabled_tools") {
            current.insert("enabled_tools", old.clone());
        }
    }
    Some(())
}

/// Whether every tool setting of `entry` has the type Codex reads.
fn readable(entry: &Item) -> bool {
    let text = |item: Option<&Item>| item.is_none_or(Item::is_str);
    let names = |key| {
        entry.get(key).is_none_or(|item| {
            item.as_array()
                .is_some_and(|names| names.iter().all(toml_edit::Value::is_str))
        })
    };
    text(entry.get("default_tools_approval_mode"))
        && names("enabled_tools")
        && names("disabled_tools")
        && entry.get("tools").is_none_or(|tools| {
            tools.as_table_like().is_some_and(|tools| {
                tools
                    .iter()
                    .all(|(_, tool)| tool.is_table_like() && text(tool.get("approval_mode")))
            })
        })
}

/// Whether `mode` may be Relay's own approval of the tool `name`. The person
/// may have written the same, so it only ever yields to a stricter choice.
fn written_approval(name: &str, mode: Option<&Item>) -> bool {
    (MESSAGING_TOOLS.contains(&name) || LAUNCH_TOOLS.contains(&name))
        && mode.and_then(Item::as_str) == Some("approve")
}

fn drop_written_approvals(entry: &mut dyn toml_edit::TableLike) {
    let Some(tools) = entry.get_mut("tools").and_then(Item::as_table_like_mut) else {
        return;
    };
    let written: Vec<_> = tools
        .iter()
        .filter(|(name, tool)| written_approval(name, tool.get("approval_mode")))
        .map(|(name, _)| name.to_string())
        .collect();
    for name in written {
        let Some(tool) = tools.get_mut(&name).and_then(Item::as_table_like_mut) else {
            continue;
        };
        tool.remove("approval_mode");
        if tool.is_empty() {
            tools.remove(&name);
        }
    }
}

/// Asks for approval whenever either mode could, as Codex's own
/// `AppToolApproval::restrict_to` does: `auto` and `writes` each ask where
/// the other may not, so the two together are `prompt`.
fn restricted<'a>(mode: &'a str, by: &'a str) -> &'a str {
    match (mode, by) {
        ("approve", stricter) | (stricter, "approve") => stricter,
        (mode, by) if mode == by => mode,
        _ => "prompt",
    }
}

/// The approval a previous one adds to what `applies` to its tool now, if
/// any. One as strict as that is kept, in case the default changes.
fn added_approval<'a>(applies: Option<&'a str>, previous: &'a str) -> Option<&'a str> {
    let Some(applies) = applies else {
        return Some(previous);
    };
    let mode = restricted(applies, previous);
    (mode != "approve" && (mode != applies || mode == previous)).then_some(mode)
}

/// Adds each setting of the previous entry's tools that the current entry
/// has no choice of its own for. A previous approval restricts what applies
/// to the tool now, Relay's own approval or the current entry's
/// `own_default`, and never loosens it.
fn keep_tools(
    current: &mut dyn toml_edit::TableLike,
    old: &dyn toml_edit::TableLike,
    own_default: Option<&str>,
) -> Option<()> {
    if !current.contains_key("tools") {
        current.insert("tools", Item::Value(toml_edit::InlineTable::new().into()));
    }
    let kept = current.get_mut("tools")?.as_table_like_mut()?;
    for (name, tool) in old.iter() {
        for (key, setting) in tool.as_table_like()?.iter() {
            let chosen = kept.get(name).and_then(|tool| tool.get(key));
            let yields = key == "approval_mode" && written_approval(name, chosen);
            if chosen.is_some() && !yields {
                continue;
            }
            // As a value, which fits a tool table of either form.
            let mut setting = Item::Value(setting.clone().into_value().ok()?);
            if key == "approval_mode" {
                let applies = chosen.and_then(Item::as_str).or(own_default);
                let Some(mode) = added_approval(applies, setting.as_str()?) else {
                    continue;
                };
                setting = value(mode);
            }
            if !kept.contains_key(name) {
                kept.insert(name, Item::Value(toml_edit::InlineTable::new().into()));
            }
            kept.get_mut(name)?
                .as_table_like_mut()?
                .insert(key, setting);
        }
    }
    Some(())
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

#[cfg(test)]
#[path = "tool_settings_tests.rs"]
mod tests;
