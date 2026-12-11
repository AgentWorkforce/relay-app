//! Public ACP v1 child -> v2 Desktop shapes. This module conveys no authority:
//! it neither submits a prompt nor answers a permission request. The managed
//! dispatcher validates IDs/session ownership and drives the foreground state.
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Protocol,
    Session,
    Shape,
    Unsupported,
}
impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid Devin wire state: {self:?}")
    }
}
impl std::error::Error for Invalid {}

pub fn initialize_request(client: &Value) -> Result<Value, Invalid> {
    if client["protocolVersion"].as_u64().is_none_or(|v| v < 2) {
        return Err(Invalid::Protocol);
    }
    Ok(json!({
        "protocolVersion":1,
        "clientInfo":client.get("info").cloned().unwrap_or(json!({})),
        "clientCapabilities":{
            "fs":{"readTextFile":false,"writeTextFile":false},
            "terminal":false,
            "elicitation":client["capabilities"].get("elicitation").cloned().unwrap_or(json!({}))
        }
    }))
}

pub fn initialize_response(child: &Value) -> Result<Value, Invalid> {
    if child["protocolVersion"] != 1 || !child["agentInfo"].is_object() {
        return Err(Invalid::Protocol);
    }
    let mut prompt = serde_json::Map::new();
    for key in ["image", "audio", "embeddedContext"] {
        if child["agentCapabilities"]["promptCapabilities"][key] == true {
            prompt.insert(key.into(), json!({}));
        }
    }
    let mut mcp = serde_json::Map::new();
    // Stdio is the v1 baseline; extensions are only advertised when the
    // child actually supports them. No authentication mode is broadened.
    mcp.insert("stdio".into(), json!({}));
    for key in ["http", "sse"] {
        if child["agentCapabilities"]["mcpCapabilities"][key] == true {
            mcp.insert(key.into(), json!({}));
        }
    }
    Ok(
        json!({"protocolVersion":2,"info":child["agentInfo"],"capabilities":{"session":{"prompt":prompt,"mcp":mcp}},"authMethods":[]}),
    )
}

pub fn config_options(value: &Value) -> Result<Value, Invalid> {
    let Some(options) = value.as_array() else {
        return Err(Invalid::Shape);
    };
    options
        .iter()
        .map(|option| {
            let mut option = option.as_object().cloned().ok_or(Invalid::Shape)?;
            let id = option
                .remove("id")
                .or_else(|| option.remove("configId"))
                .filter(|id| id.is_string())
                .ok_or(Invalid::Shape)?;
            option.insert("configId".into(), id);
            if let Some(Value::Array(choices)) = option.get_mut("options") {
                for choice in choices {
                    if let Some(group) = choice.as_object_mut() {
                        if let Some(id) = group.remove("group") {
                            group.insert("groupId".into(), id);
                        }
                    }
                }
            }
            Ok(Value::Object(option))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

pub fn commands(value: &Value) -> Result<Value, Invalid> {
    let Some(commands) = value.as_array() else {
        return Err(Invalid::Shape);
    };
    commands
        .iter()
        .map(|command| {
            let mut command = command.as_object().cloned().ok_or(Invalid::Shape)?;
            command.insert("type".into(), json!("command"));
            if let Some(Value::Object(input)) = command.get_mut("input") {
                input.entry("type").or_insert(json!("unstructured"));
            }
            Ok(Value::Object(command))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

pub fn permission(params: &Value, session: &str) -> Result<Value, Invalid> {
    if params["sessionId"].as_str() != Some(session) {
        return Err(Invalid::Session);
    }
    let mut mapped = params.as_object().cloned().ok_or(Invalid::Shape)?;
    let tool = mapped
        .remove("toolCall")
        .filter(Value::is_object)
        .ok_or(Invalid::Shape)?;
    if !params["options"]
        .as_array()
        .is_some_and(|options| !options.is_empty())
    {
        return Err(Invalid::Shape);
    }
    let title = tool["title"]
        .as_str()
        .filter(|title| !title.is_empty())
        .unwrap_or("Devin requests permission");
    mapped.insert("title".into(), json!(title));
    mapped.insert(
        "subject".into(),
        json!({"type":"tool_call","toolCall":tool}),
    );
    Ok(Value::Object(mapped))
}

/// The adapter supplies a stable message ID for each current correlated
/// message/thought stream. Unknown display variants return Unsupported so the
/// actor can ignore them without ending the authenticated connection. This
/// mapper never grants permission or changes foreground authority.
pub fn update(params: &Value, session: &str, message: &str) -> Result<Value, Invalid> {
    if params["sessionId"].as_str() != Some(session) {
        return Err(Invalid::Session);
    }
    let mut update = params["update"]
        .as_object()
        .cloned()
        .ok_or(Invalid::Shape)?;
    let kind = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .ok_or(Invalid::Shape)?
        .to_owned();
    match kind.as_str() {
        "agent_message_chunk" | "agent_thought_chunk" => {
            if message.is_empty() {
                return Err(Invalid::Shape);
            }
            update.insert("messageId".into(), json!(message));
        }
        "tool_call" => {
            update.insert("sessionUpdate".into(), json!("tool_call_update"));
        }
        "tool_call_update" | "usage_update" | "session_info_update" => {}
        "plan" => {
            let entries = update
                .remove("entries")
                .filter(Value::is_array)
                .ok_or(Invalid::Shape)?;
            update=json!({"sessionUpdate":"plan_update","plan":{"type":"items","planId":"devin-plan","entries":entries}}).as_object().ok_or(Invalid::Shape)?.clone();
        }
        "config_option_update" => {
            let mapped = config_options(update.get("configOptions").ok_or(Invalid::Shape)?)?;
            update.insert("configOptions".into(), mapped);
        }
        "available_commands_update" => {
            let mapped = commands(update.get("availableCommands").ok_or(Invalid::Shape)?)?;
            update.insert("availableCommands".into(), mapped);
        }
        // User echoes and mode snapshots are managed by the session actor,
        // which has the complete inserted prompt/config snapshot.
        _ => return Err(Invalid::Unsupported),
    }
    Ok(json!({"sessionId":session,"update":update}))
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
