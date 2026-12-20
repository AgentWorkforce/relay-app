//! A conversation as a Claude Code session file.

use super::conversation::{Conversation, Item};
use super::Target;
use crate::history::acquisition::new_uuid;
use serde_json::{json, Value};

/// The version written when the uploaded session names none.
const FALLBACK_VERSION: &str = "2.1.353";

struct Writer<'a> {
    target: &'a Target<'a>,
    version: &'a str,
    parent: Option<String>,
    lines: Vec<Value>,
}

impl Writer<'_> {
    fn push(&mut self, at: i64, kind: &str, message: Value) -> anyhow::Result<&mut Value> {
        let uuid = new_uuid()?;
        self.lines.push(json!({
            "parentUuid": self.parent.replace(uuid.clone()),
            "isSidechain": false,
            "userType": "external",
            "cwd": self.target.cwd,
            "sessionId": self.target.session_id,
            "version": self.version,
            "type": kind,
            "message": message,
            "uuid": uuid,
            "timestamp": super::files::iso_ms(at),
        }));
        Ok(self.lines.last_mut().expect("a line was just pushed"))
    }

    fn agent(&mut self, at: i64, id: &str, block: Value) -> anyhow::Result<()> {
        self.push(
            at,
            "assistant",
            json!({
                "id": id, "type": "message", "role": "assistant", "model": "<synthetic>",
                "content": [block], "stop_reason": null, "stop_sequence": null,
                "usage": {"input_tokens": 0, "output_tokens": 0},
            }),
        )
        .map(|_| ())
    }
}

pub(super) fn lines(
    conversation: &Conversation,
    original: &str,
    target: &Target<'_>,
) -> anyhow::Result<Vec<Value>> {
    let mut writer = Writer {
        target,
        version: conversation
            .tool_version
            .as_deref()
            .unwrap_or(FALLBACK_VERSION),
        parent: None,
        lines: Vec::new(),
    };
    for item in &conversation.items {
        match item {
            Item::Person { at, text } => {
                writer.push(*at, "user", json!({"role": "user", "content": text}))?;
            }
            Item::Agent { at, text } => {
                let id = message_id()?;
                writer.agent(*at, &id, json!({"type": "text", "text": text}))?;
            }
            Item::Calls(calls) => {
                let id = message_id()?;
                for call in calls {
                    // The API takes an object only. Scrubbing can leave text
                    // that is no longer one.
                    let input = serde_json::from_str::<Value>(&call.arguments)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({"arguments": call.arguments}));
                    writer.agent(
                        call.at,
                        &id,
                        json!({"type": "tool_use", "id": call.id, "name": call.name, "input": input}),
                    )?;
                }
                for call in calls {
                    writer.push(
                        call.result_at,
                        "user",
                        json!({"role": "user", "content": [{
                            "type": "tool_result", "tool_use_id": call.id,
                            "content": call.result, "is_error": call.failed,
                        }]}),
                    )?;
                }
            }
        }
    }
    let notice = conversation.notice(target.cwd);
    writer.push(
        target.now_ms,
        "user",
        json!({"role": "user", "content": format!("<system-reminder>\n{notice}\n</system-reminder>")}),
    )?["isMeta"] = json!(true);
    // History links the copy to its original from this field.
    writer.lines[0]["continuedFromSessionId"] = json!(original);
    Ok(writer.lines)
}

fn message_id() -> anyhow::Result<String> {
    Ok(format!("msg_{}", &new_uuid()?.replace('-', "")[..24]))
}
