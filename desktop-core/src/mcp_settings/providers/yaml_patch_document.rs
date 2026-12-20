//! DeepSeek Harness's `cordis.patch.yml`: a top-level YAML list of patches
//! that the harness applies on top of every profile. An MCP server is one
//! `insert` entry for the `@deepseek-ai/dsh-mcp-client` plugin, keyed by its
//! `config.serverName`.
//!
//! Agent Relay writes its server as one block between two marker comments and
//! never rewrites any other line: a block marked by `relay init` or by this app
//! is replaced or removed, and every other line, comment and line ending stays
//! byte for byte. A file that is not a top-level list of patches, or an Agent
//! Relay server written by hand outside a marked block, is left unchanged.
use super::*;
use serde_yaml::Value as Yaml;

/// The plugin that turns a patch entry into one MCP server.
pub(super) const PLUGIN: &str = "@deepseek-ai/dsh-mcp-client";
const BEGIN: &str = "# >>> agent-relay (Agent Relay app) >>>";
const END: &str = "# <<< agent-relay (Agent Relay app) <<<";
/// The start of any marker Agent Relay writes, `relay init`'s included.
const BEGIN_PREFIX: &str = "# >>> agent-relay (";
const END_PREFIX: &str = "# <<< agent-relay (";

fn parse(original: &str) -> Result<Vec<Yaml>> {
    if original.trim().is_empty() {
        return Ok(Vec::new());
    }
    match serde_yaml::from_str::<Yaml>(original)
        .map_err(|_| "Malformed DeepSeek Harness patch file")?
    {
        Yaml::Null => Ok(Vec::new()),
        Yaml::Sequence(items) => Ok(items),
        _ => Err("DeepSeek Harness patch file must be a top-level list of patches".into()),
    }
}

/// A YAML value as JSON. Tagged values such as `!!js` expressions are kept as
/// their tag and text, so they never match an Agent Relay entry.
fn json_of(value: &Yaml) -> Value {
    match value {
        Yaml::Null => Value::Null,
        Yaml::Bool(value) => json!(value),
        Yaml::Number(number) => serde_json::to_value(number).unwrap_or(Value::Null),
        Yaml::String(text) => json!(text),
        Yaml::Sequence(items) => Value::Array(items.iter().map(json_of).collect()),
        Yaml::Mapping(map) => Value::Object(
            map.iter()
                .filter_map(|(key, value)| Some((key.as_str()?.to_string(), json_of(value))))
                .collect(),
        ),
        Yaml::Tagged(tagged) => {
            json!({ "tag": tagged.tag.to_string(), "value": json_of(&tagged.value) })
        }
    }
}

/// Every MCP client entry in the file, by server name, as the flat entry
/// (`transport`, `url`, `headers`, `command`, …) Agent Relay compares.
pub(super) fn servers(original: &str) -> Result<Map<String, Value>> {
    let mut servers = Map::new();
    for patch in parse(original)? {
        let Some(inserted) = patch.get("insert").and_then(Yaml::as_sequence) else {
            continue;
        };
        for entry in inserted {
            if entry.get("name").and_then(Yaml::as_str) != Some(PLUGIN) {
                continue;
            }
            let Value::Object(mut config) = entry.get("config").map(json_of).unwrap_or_default()
            else {
                continue;
            };
            let Some(Value::String(name)) = config.remove("serverName") else {
                continue;
            };
            servers.insert(name, Value::Object(config));
        }
    }
    Ok(servers)
}

/// Where each marked block is: from its first line to past its end marker's
/// line break.
fn blocks(text: &str) -> Result<Vec<(usize, usize)>> {
    let mut found = Vec::new();
    let mut start = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end();
        if trimmed.starts_with(BEGIN_PREFIX) {
            if start.is_some() {
                return Err(
                    "Unbalanced Agent Relay markers in the DeepSeek Harness patch file".into(),
                );
            }
            start = Some(offset);
        } else if trimmed.starts_with(END_PREFIX) {
            let begin = start
                .take()
                .ok_or("Unbalanced Agent Relay markers in the DeepSeek Harness patch file")?;
            found.push((begin, offset + line.len()));
        }
        offset += line.len();
    }
    if start.is_some() {
        return Err("Unbalanced Agent Relay markers in the DeepSeek Harness patch file".into());
    }
    Ok(found)
}

/// The text with every marked block taken out, and no run of blank lines
/// left where one was.
fn without_blocks(text: &str, eol: &str) -> Result<String> {
    let mut rest = String::new();
    let mut from = 0;
    for (start, end) in blocks(text)? {
        let before = &text[from..start];
        let trimmed = before.trim_end_matches(['\r', '\n']);
        rest.push_str(trimmed);
        if !trimmed.is_empty() {
            rest.push_str(eol);
        }
        from = end;
    }
    rest.push_str(&text[from..]);
    Ok(rest)
}

/// The lines that are neither blank nor comments.
fn entries(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .collect()
}

fn block(entry: &Value, eol: &str) -> Result<String> {
    let mut config = json!({ "serverName": NAME });
    if let (Some(config), Some(entry)) = (config.as_object_mut(), entry.as_object()) {
        config.extend(entry.clone());
    }
    let patch =
        json!([{ "insert": [{ "id": format!("mcp-{NAME}"), "name": PLUGIN, "config": config }] }]);
    let body = serde_yaml::to_string(&patch).map_err(|_| "Cannot encode DeepSeek Harness patch")?;
    Ok(format!("{BEGIN}\n{body}{END}\n").replace('\n', eol))
}

/// The patch file with Agent Relay's server installed (`hosted`) or removed.
pub(super) fn render(
    original: &str,
    hosted: Option<&HostedConfig>,
    endpoint: Option<&str>,
) -> Result<String> {
    let mut expected = servers(original)?;
    let before = expected.clone();
    update_servers(&mut expected, hosted, endpoint, Provider::DeepSeek, None)?;
    if before == expected {
        return Ok(original.into());
    }
    let eol = if original.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let rest = without_blocks(original, eol)?;
    if servers(&rest)?
        .values()
        .any(|entry| managed_for(Provider::DeepSeek, entry, endpoint, None))
    {
        return Err("The DeepSeek Harness patch file has an Agent Relay server outside Agent Relay's marked block; remove it by hand".into());
    }
    let listed = entries(&rest);
    let edited = match hosted {
        Some(hosted) => {
            let ours = block(&hosted.entry(Provider::DeepSeek), eol)?;
            match listed.as_slice() {
                [] => format!(
                    "{rest}{}{ours}",
                    if rest.is_empty() || rest.ends_with('\n') {
                        ""
                    } else {
                        eol
                    }
                ),
                // An empty list becomes the list holding ours.
                [only] if only.trim() == "[]" => {
                    let kept: Vec<&str> = rest.lines().filter(|line| line.trim() != "[]").collect();
                    let kept = kept.join(eol);
                    let kept = kept.trim_end();
                    if kept.is_empty() {
                        ours
                    } else {
                        format!("{kept}{eol}{eol}{ours}")
                    }
                }
                [first, ..] if first.starts_with("- ") => {
                    let gap = if rest.ends_with('\n') {
                        eol.to_string()
                    } else {
                        format!("{eol}{eol}")
                    };
                    format!("{rest}{gap}{ours}")
                }
                _ => {
                    return Err(
                        "DeepSeek Harness patch file must be a top-level list of patches".into(),
                    )
                }
            }
        }
        // DeepSeek Harness refuses a patch file with no entries, so one left
        // empty or with only comments gets an empty list.
        None if listed.is_empty() => {
            let gap = if rest.is_empty() || rest.ends_with('\n') {
                ""
            } else {
                eol
            };
            format!("{rest}{gap}[]{eol}")
        }
        None => rest,
    };
    if servers(&edited)? != expected {
        return Err("Could not safely edit the DeepSeek Harness patch file".into());
    }
    Ok(edited)
}
