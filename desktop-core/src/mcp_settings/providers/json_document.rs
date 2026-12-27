//! Preserve all text outside the affected MCP container, including JSONC/JSON5
//! comments. Reparse the edited document before returning it to the writer.
use super::*;
mod spans;

fn parse(original: &str) -> Result<Value> {
    if original.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value =
        json5::from_str(original).map_err(|_| "Malformed provider JSON configuration")?;
    if !value.is_object() {
        return Err("Provider configuration must be an object".into());
    }
    Ok(value)
}

fn route(provider: Provider, value: &Value) -> Result<Vec<&'static str>> {
    match provider {
        Provider::OpenCodeV1 => Ok(vec!["mcp"]),
        Provider::OpenCodeV2 | Provider::OpenClaw => Ok(vec!["mcp", "servers"]),
        Provider::Muse => {
            if value.get("mcpServers").is_some() && value.get("mcp_servers").is_some() {
                return Err("Muse has conflicting MCP configuration schemas".into());
            }
            if value.get("schema_version").is_some_and(|v| v != &json!(1)) {
                return Err("Unsupported Muse configuration schema".into());
            }
            Ok(vec![if value.get("mcp_servers").is_some() {
                "mcp_servers"
            } else {
                "mcpServers"
            }])
        }
        Provider::Copilot => Ok(vec!["servers"]),
        _ => Ok(vec!["mcpServers"]),
    }
}

/// Whether `value` is something OpenCode reads as one MCP server directly
/// under `mcp`: an OpenCode 1 local or remote entry, or the `{"enabled": …}`
/// override OpenCode 1 allows for a server defined elsewhere. Both OpenCode
/// 1.18 and 2.x decide by this shape, not by the key: a server may be named
/// `servers` or `timeout`.
fn opencode_server(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    matches!(
        object.get("type").and_then(Value::as_str),
        Some("local" | "remote")
    ) || (object.len() == 1 && object.get("enabled").is_some_and(Value::is_boolean))
}

/// Whether `key` in `mcp` is OpenCode 2's own structure (its `servers`
/// container or its `timeout` defaults) rather than a server of that name.
fn opencode_structural(key: &str, value: &Value) -> bool {
    matches!(key, "servers" | "timeout") && !opencode_server(value)
}

/// An OpenCode file's servers split by where they sit: directly under `mcp`
/// (OpenCode 1's place) and under `mcp.servers` (OpenCode 2's). OpenCode
/// 1.18 and 2.x each read both places (verified with 1.18.30 and 2.5.1),
/// so Agent Relay never moves a person's servers between them: it only puts
/// its own entry where the installed version keeps servers and takes its own
/// entries out of the other place.
struct OpenCodeServers {
    mcp: Map<String, Value>,
    top: Map<String, Value>,
    /// `None` when there is no `mcp.servers` container (or `servers` is a
    /// server of that name).
    nested: Option<Map<String, Value>>,
}

fn opencode_servers(source: &str, value: &Value) -> Result<OpenCodeServers> {
    // A duplicated `mcp` or `servers` key is read as its last copy by
    // OpenCode, hiding the first one's servers: fail closed rather than edit
    // or judge only one of them.
    spans::unique(source, &["mcp", "servers"])?;
    let mcp = match value.get("mcp") {
        None => Map::new(),
        Some(Value::Object(mcp)) => mcp.clone(),
        Some(_) => return Err("OpenCode MCP configuration must be an object".into()),
    };
    let nested = match mcp.get("servers") {
        Some(servers) if opencode_structural("servers", servers) => Some(
            servers
                .as_object()
                .ok_or("OpenCode MCP servers must be an object")?
                .clone(),
        ),
        _ => None,
    };
    let top = mcp
        .iter()
        .filter(|(key, entry)| !opencode_structural(key, entry))
        .map(|(key, entry)| (key.clone(), entry.clone()))
        .collect();
    Ok(OpenCodeServers { mcp, top, nested })
}

/// Whether OpenCode's file is laid out for OpenCode 2: it has an
/// `mcp.servers` container or OpenCode 2's `mcp.timeout` defaults. Used
/// only when the installed OpenCode's version cannot be read.
pub(super) fn opencode_2_layout(original: &str) -> bool {
    parse(original).ok().is_some_and(|value| {
        value["mcp"].as_object().is_some_and(|mcp| {
            mcp.iter()
                .any(|(key, entry)| opencode_structural(key, entry))
        })
    })
}

/// The servers OpenCode keeps in the place the other OpenCode version uses
/// (`mcp.servers` for OpenCode 1, directly under `mcp` for OpenCode 2), for
/// judging whether any of Agent Relay's entries remain there. Empty for every
/// other provider.
pub(super) fn opencode_elsewhere(provider: Provider, original: &str) -> Result<Map<String, Value>> {
    if !matches!(provider, Provider::OpenCodeV1 | Provider::OpenCodeV2) {
        return Ok(Map::new());
    }
    let value = parse(original)?;
    let source = if original.trim().is_empty() {
        "{}"
    } else {
        original
    };
    let servers = opencode_servers(source, &value)?;
    Ok(if provider == Provider::OpenCodeV1 {
        servers.nested.unwrap_or_default()
    } else {
        servers.top
    })
}

fn at<'a>(value: &'a Value, path: &[&str]) -> Result<Option<&'a Map<String, Value>>> {
    let mut current = value;
    for key in path {
        let object = current
            .as_object()
            .ok_or("MCP configuration must be an object")?;
        let Some(next) = object.get(*key) else {
            return Ok(None);
        };
        current = next;
    }
    current
        .as_object()
        .map(Some)
        .ok_or_else(|| "MCP servers must be an object".into())
}

pub(super) fn servers(provider: Provider, original: &str) -> Result<Map<String, Value>> {
    let value = parse(original)?;
    let source = if original.trim().is_empty() {
        "{}"
    } else {
        original
    };
    match provider {
        Provider::OpenCodeV1 => return Ok(opencode_servers(source, &value)?.top),
        Provider::OpenCodeV2 => {
            return Ok(opencode_servers(source, &value)?.nested.unwrap_or_default())
        }
        _ => {}
    }
    let route = route(provider, &value)?;
    let mut servers = at(&value, &route)?.cloned().unwrap_or_default();
    if provider == Provider::Muse && route == ["mcp_servers"] {
        for entry in servers.values_mut() {
            if entry.get("type").is_some() && entry.get("transport").is_some() {
                return Err("Muse MCP entry has conflicting transports".into());
            }
            if entry["transport"] == "streamable_http" {
                if let Some(object) = entry.as_object_mut() {
                    object.remove("transport");
                    object.insert("type".into(), json!("streamable-http"));
                }
            }
        }
    }
    Ok(servers)
}

pub(super) fn render(
    provider: Provider,
    original: &str,
    hosted: Option<&HostedConfig>,
    endpoint: Option<&str>,
    helper: Option<&Path>,
) -> Result<String> {
    if matches!(provider, Provider::OpenCodeV1 | Provider::OpenCodeV2) {
        return render_opencode(provider, original, hosted, endpoint, helper);
    }
    let mut value = parse(original)?;
    let mut result = if original.trim().is_empty() {
        "{}".to_string()
    } else {
        original.to_string()
    };
    let route = route(provider, &value)?;
    let mut servers = at(&value, &route)?.cloned().unwrap_or_default();
    let before = servers.clone();
    update_servers(&mut servers, hosted, endpoint, provider, helper)?;
    if provider == Provider::Muse && route == ["mcp_servers"] && hosted.is_some() {
        let object = servers
            .get_mut(NAME)
            .and_then(Value::as_object_mut)
            .ok_or("Missing Muse server")?;
        object.remove("type");
        object.insert("transport".into(), json!("streamable_http"));
    }
    if before != servers {
        let new = Value::Object(servers);
        set(&mut value, &route, new.clone())?;
        result = spans::replace(&result, &route, &new)?;
    }
    if provider == Provider::Muse && hosted.is_some() && value.get("schema_version").is_none() {
        value["schema_version"] = json!(1);
        result = spans::replace(&result, &["schema_version"], &json!(1))?;
    }
    if parse(&result)? != value {
        return Err("Could not safely edit provider JSON configuration".into());
    }
    if value == parse(original)? {
        return Ok(original.to_string());
    }
    Ok(result)
}

/// OpenCode's file with Agent Relay's entry where `provider`'s OpenCode
/// keeps servers (directly under `mcp` for OpenCode 1, under `mcp.servers`
/// for OpenCode 2) and none of its entries in the other place. A person's
/// own servers stay exactly where and as they are, in either place: both
/// OpenCode versions read both. A different server already using Agent
/// Relay's name in either place is refused, since OpenCode 1 lets the one
/// directly under `mcp` win and OpenCode 2 the one under `mcp.servers`.
/// Only the containers that change are rewritten: `mcp.servers` alone when
/// only it changes, otherwise `mcp`.
fn render_opencode(
    provider: Provider,
    original: &str,
    hosted: Option<&HostedConfig>,
    endpoint: Option<&str>,
    helper: Option<&Path>,
) -> Result<String> {
    let value = parse(original)?;
    let source = if original.trim().is_empty() {
        "{}".to_string()
    } else {
        original.to_string()
    };
    let OpenCodeServers {
        mcp,
        mut top,
        nested,
    } = opencode_servers(&source, &value)?;
    let had_nested = nested.is_some();
    let mut nested = nested.unwrap_or_default();
    let (before_top, before_nested) = (top.clone(), nested.clone());
    let v2 = provider == Provider::OpenCodeV2;
    let name = provider.server_name();
    if v2 && hosted.is_some() && !had_nested && mcp.contains_key("servers") {
        return Err("A server named servers takes the place of OpenCode 2's servers list; rename it before connecting".into());
    }
    let (target, elsewhere) = if v2 {
        (&mut nested, &mut top)
    } else {
        (&mut top, &mut nested)
    };
    if hosted.is_some()
        && elsewhere
            .get(name)
            .is_some_and(|entry| !managed_for(provider, entry, endpoint, helper))
    {
        return Err(format!("A different server already uses the {name} name"));
    }
    elsewhere.retain(|_, entry| !managed_for(provider, entry, endpoint, helper));
    update_servers(target, hosted, endpoint, provider, helper)?;
    let top_changed = top != before_top;
    let nested_changed = nested != before_nested;
    if !top_changed && !nested_changed {
        return Ok(original.to_string());
    }
    let mut expected = value.clone();
    let result = if top_changed
        || !value.get("mcp").is_some_and(Value::is_object)
        || (!v2 && nested.is_empty())
    {
        // Rebuild `mcp`: OpenCode 2's structure is kept as it was (with
        // `servers` updated), every other server is kept as written, and a
        // `servers` container that only held Agent Relay's entries is
        // dropped for OpenCode 1.
        let mut out = Map::new();
        for (key, entry) in &mcp {
            if opencode_structural(key, entry) {
                if key == "servers" {
                    if !(nested.is_empty() && !before_nested.is_empty() && !v2) {
                        out.insert(key.clone(), Value::Object(nested.clone()));
                    }
                } else {
                    out.insert(key.clone(), entry.clone());
                }
            } else if let Some(entry) = top.get(key) {
                out.insert(key.clone(), entry.clone());
            }
        }
        for (key, entry) in &top {
            if !out.contains_key(key) {
                out.insert(key.clone(), entry.clone());
            }
        }
        if !had_nested && !nested.is_empty() {
            out.insert("servers".into(), Value::Object(nested.clone()));
        }
        let out = Value::Object(out);
        set(&mut expected, &["mcp"], out.clone())?;
        spans::replace(&source, &["mcp"], &out)?
    } else {
        let out = Value::Object(nested.clone());
        set(&mut expected, &["mcp", "servers"], out.clone())?;
        spans::replace(&source, &["mcp", "servers"], &out)?
    };
    if parse(&result)? != expected {
        return Err("Could not safely edit provider JSON configuration".into());
    }
    if expected == parse(original)? {
        return Ok(original.to_string());
    }
    Ok(result)
}

/// Remove this attempt's exact owned entries, restore prior owned entries only
/// into vacant names, and retain current foreign servers and all other fields.
pub(super) fn restore_copilot(
    provider: Provider,
    current: &str,
    original: &str,
    hosted: &HostedConfig,
    helper: Option<&Path>,
) -> Result<String> {
    let mut value = parse(current)?;
    let path = route(provider, &value)?;
    let mut servers = at(&value, &path)?.cloned().unwrap_or_default();
    let before = servers.clone();
    let expected = hosted.entry(provider);
    servers.retain(|_, entry| entry != &expected);
    for (name, entry) in self::servers(provider, original)? {
        if managed_for(provider, &entry, Some(&hosted.endpoint), helper) {
            servers.entry(name).or_insert(entry);
        }
    }
    if before == servers {
        return Ok(current.to_string());
    }
    let replacement = Value::Object(servers);
    set(&mut value, &path, replacement.clone())?;
    let result = spans::replace(current, &path, &replacement)?;
    if parse(&result)? != value {
        return Err("Cannot safely roll back Copilot JSON".into());
    }
    Ok(result)
}

fn set(value: &mut Value, path: &[&str], replacement: Value) -> Result<()> {
    let (key, remaining) = path.split_first().ok_or("Missing MCP configuration path")?;
    let object = value
        .as_object_mut()
        .ok_or("MCP configuration must be an object")?;
    if remaining.is_empty() {
        object.insert((*key).into(), replacement);
    } else {
        set(
            object.entry(*key).or_insert_with(|| json!({})),
            remaining,
            replacement,
        )?;
    }
    Ok(())
}
