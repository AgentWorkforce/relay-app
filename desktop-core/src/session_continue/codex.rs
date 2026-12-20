//! A conversation as a Codex session file.

use super::conversation::{Call, Conversation, Item};
use super::files::iso_ms;
use super::Target;
use serde_json::{json, Value};

/// The version written when the uploaded session names none.
const FALLBACK_VERSION: &str = "0.170.0";

/// A thread id of now: Codex's are time-ordered (version 7) UUIDs.
pub(super) fn thread_id(now_ms: i64) -> anyhow::Result<String> {
    let random = crate::history::acquisition::new_uuid()?;
    let time = format!("{:012x}", now_ms.max(0));
    Ok(format!(
        "{}-{}-7{}",
        &time[..8],
        &time[8..12],
        &random[15..]
    ))
}

/// The input of a freeform tool, which capture records as its one argument.
fn freeform(call: &Call) -> Option<String> {
    match serde_json::from_str::<Value>(&call.arguments).ok()? {
        Value::Object(arguments) if arguments.len() == 1 => {
            arguments.get("input")?.as_str().map(str::to_string)
        }
        _ => None,
    }
}

pub(super) fn lines(
    conversation: &Conversation,
    original: &str,
    target: &Target<'_>,
) -> Vec<Value> {
    let now = iso_ms(target.now_ms);
    let version = conversation
        .tool_version
        .as_deref()
        .unwrap_or(FALLBACK_VERSION);
    let mut lines = vec![
        json!({"timestamp": now, "type": "session_meta", "payload": {
            "id": target.session_id, "timestamp": now, "cwd": target.cwd,
            "originator": "codex_cli_rs", "cli_version": version, "source": "cli",
            "model_provider": "openai",
        }}),
    ];
    // Codex refuses the whole file over an original that is not a thread id.
    if crate::history::acquisition::valid_uuid(original) {
        lines[0]["payload"]["forked_from_id"] = json!(original);
        lines[0]["payload"]["thread_source"] = json!("user");
    }
    let mut push = |at: i64, payload: Value| {
        lines.push(json!({"timestamp": iso_ms(at), "type": "response_item", "payload": payload}))
    };
    for item in &conversation.items {
        match item {
            Item::Person { at, text } => push(*at, message("user", "input_text", text)),
            Item::Agent { at, text } => push(*at, message("assistant", "output_text", text)),
            Item::Calls(calls) => {
                for call in calls {
                    push(
                        call.at,
                        match freeform(call) {
                            Some(input) => json!({"type": "custom_tool_call", "call_id": call.id,
                                "name": call.name, "input": input}),
                            None => json!({"type": "function_call", "call_id": call.id,
                                "name": call.name, "arguments": call.arguments}),
                        },
                    );
                }
                for call in calls {
                    let kind = if freeform(call).is_some() {
                        "custom_tool_call_output"
                    } else {
                        "function_call_output"
                    };
                    push(
                        call.result_at,
                        json!({"type": kind, "call_id": call.id, "output": call.result}),
                    );
                }
            }
        }
    }
    push(
        target.now_ms,
        message("developer", "input_text", &conversation.notice(target.cwd)),
    );
    lines
}

fn message(role: &str, kind: &str, text: &str) -> Value {
    json!({"type": "message", "role": role, "content": [{"type": kind, "text": text}]})
}
