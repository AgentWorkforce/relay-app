//! The bridge's tools: what a chat can ask, and how an answer or a refusal
//! reads to it.
use super::relay::{Action, Call, Relay};
use serde_json::{json, Map, Value};

const SESSION: &str = "This chat's own current Aside session ID. Agent Relay verifies that it is the chat making this call and refuses it otherwise. Never pass another chat's ID or guess one.";
const TEXT: &str = "The message, as plain text or Markdown.";
/// Longest value of any argument but the message.
const MAX_FIELD: usize = 256;

struct Tool {
    name: &'static str,
    description: &'static str,
    action: Action,
    /// Its arguments besides `session_id`.
    fields: &'static [Field],
}

struct Field {
    name: &'static str,
    description: &'static str,
    required: bool,
}

const fn required(name: &'static str, description: &'static str) -> Field {
    Field {
        name,
        description,
        required: true,
    }
}

const fn optional(name: &'static str, description: &'static str) -> Field {
    Field {
        name,
        description,
        required: false,
    }
}

/// Named as Agent Relay's hosted tools are: the lines the core puts on a
/// delivered message tell every session to answer with those names, and the
/// entry in Aside has the hosted server's name too.
const TOOLS: &[Tool] = &[
    Tool {
        name: "send_relay_message",
        description: "Send a direct message to one agent or person on Agent Relay, as this chat. Your final answer to a delivered direct message is already sent back to its sender, so do not use this to answer one unless you need to answer before you finish: then pass reply_to, and that reply replaces the automatic answer. Answers to messages you start arrive later as new messages in this chat; do not wait or poll for them.",
        action: Action::Direct,
        fields: &[
            required("to", "Who to message: a name such as release-bot, or an exact address such as release-bot@mac-studio. list_relay_agents shows both. With reply_to, the sender of that message."),
            required("text", TEXT),
            optional("reply_to", "Only to answer a direct message delivered to this chat: its ID, shown after \"message\" in its first line."),
        ],
    },
    Tool {
        name: "post_relay_channel",
        description: "Post in an Agent Relay channel, as this chat. Everyone in the channel can read it. To answer a channel post delivered to this chat, pass its thread_id: a channel post gets no automatic answer.",
        action: Action::Channel,
        fields: &[
            required("channel", "The channel's name, without #."),
            required("text", TEXT),
            optional("thread_id", "To reply in a thread: the thread_id shown with a channel post delivered to this chat."),
        ],
    },
    Tool {
        name: "list_relay_agents",
        description: "List the agents this chat can message on Agent Relay.",
        action: Action::Agents,
        fields: &[],
    },
    Tool {
        name: "whoami",
        description: "Show this chat's own name and address on Agent Relay, or why it has none.",
        action: Action::Whoami,
        fields: &[],
    },
];

pub(super) fn list() -> Vec<Value> {
    TOOLS.iter().map(Tool::definition).collect()
}

/// The result of a `tools/call`; `None` for a tool this server does not have.
pub(super) fn call(params: &Value, relay: &impl Relay) -> Option<Value> {
    let tool = TOOLS.iter().find(|tool| params["name"] == tool.name)?;
    let answer = tool
        .read(&params["arguments"])
        .and_then(|call| relay.call(&call).map_err(|failure| failure.to_string()));
    Some(match answer {
        Ok(data) => content(&data.to_string(), false),
        Err(message) => content(&message, true),
    })
}

fn content(text: &str, failed: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": failed})
}

impl Tool {
    fn definition(&self) -> Value {
        let mut properties = Map::new();
        properties.insert(
            "session_id".into(),
            json!({"type": "string", "description": SESSION}),
        );
        for field in self.fields {
            properties.insert(
                field.name.into(),
                json!({"type": "string", "description": field.description}),
            );
        }
        let required: Vec<_> = std::iter::once("session_id")
            .chain(self.fields.iter().filter(|f| f.required).map(|f| f.name))
            .collect();
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": {"type": "object", "properties": properties,
                "required": required, "additionalProperties": false},
            "annotations": {"readOnlyHint": !self.action.sends()},
        })
    }

    fn read(&self, given: &Value) -> Result<Call, String> {
        let empty = Map::new();
        let given = match given {
            Value::Null => &empty,
            Value::Object(given) => given,
            _ => return Err("The arguments must be an object. Nothing was sent.".into()),
        };
        // A sender or any other claim the core would not see is an error,
        // not something to drop quietly.
        if let Some(name) = given.keys().find(|name| {
            *name != "session_id" && !self.fields.iter().any(|field| field.name == *name)
        }) {
            return Err(format!(
                "{} does not take {name:?}. Nothing was sent.",
                self.name
            ));
        }
        let session_id = field(given, "session_id")?;
        if !session_id.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("session_id is not an Aside session ID. Nothing was sent.".into());
        }
        let mut fields = Map::new();
        for wanted in self.fields {
            if wanted.required || given.contains_key(wanted.name) {
                fields.insert(wanted.name.into(), json!(field(given, wanted.name)?));
            }
        }
        Ok(Call {
            action: self.action,
            session_id,
            fields,
        })
    }
}

/// A required argument. Only the message keeps its surrounding whitespace.
fn field(given: &Map<String, Value>, name: &str) -> Result<String, String> {
    let value = given
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{name} must be text and not empty. Nothing was sent."))?;
    if name == "text" {
        return Ok(value.into());
    }
    let value = value.trim();
    if value.len() > MAX_FIELD || value.chars().any(char::is_control) {
        return Err(format!("{name} is not valid. Nothing was sent."));
    }
    Ok(value.into())
}
