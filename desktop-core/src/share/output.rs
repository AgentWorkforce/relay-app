use super::*;

fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => {
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
        Some(']') => {
            while let Some(next) = chars.next() {
                if next == '\u{7}' {
                    break;
                }
                if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
        }
        _ => {}
    }
}

pub(super) fn safe_plain_text(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            skip_escape(&mut chars);
            continue;
        }
        if (!c.is_control() || c == '\n' || c == '\t')
            && !matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        {
            result.push(c);
        }
    }
    result
}

/// Escape bidirectional formatting in terminal JSON without changing the
/// value an agent receives after parsing it.
pub(super) fn safe_json_output(value: &Value) -> String {
    let serialized = value.to_string();
    let mut result = String::with_capacity(serialized.len());
    for character in serialized.chars() {
        if character.is_control()
            || matches!(character, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        {
            result.push_str(&format!("\\u{:04x}", character as u32));
        } else {
            result.push(character);
        }
    }
    result
}

pub(super) fn safe_plain_value(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(safe_plain_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(safe_plain_value).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), safe_plain_value(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(super) fn incomplete_notice(reason: &str) -> &'static str {
    match reason {
        "session_partial" => "This transcript is incomplete because the session upload is partial.",
        "session_partial_unbounded" => {
            "This transcript is incomplete because the session upload has an unbounded gap."
        }
        _ => "This transcript is incomplete.",
    }
}

pub(super) fn plain_event(event: &Value) -> Option<String> {
    let speaker = event["actorName"]
        .as_str()
        .or_else(|| event["actorRole"].as_str())
        .or_else(|| event["role"].as_str())
        .unwrap_or("Unknown speaker");
    let speaker = safe_plain_text(speaker);
    let tool = event["toolName"].as_str().map(safe_plain_text);
    let is_tool = tool.is_some() || event["type"] == "tool_call" || event["kind"] == "tool_call";
    let content = event["content"].as_str().map(safe_plain_text);
    let mut line = format!("{speaker}: ");
    if is_tool {
        line.push_str("tool call");
        if let Some(tool) = tool {
            line.push(' ');
            line.push_str(&tool);
        }
        if let Some(status) = event["toolStatus"].as_str() {
            line.push_str(" (");
            line.push_str(&safe_plain_text(status));
            line.push(')');
        }
        if let Some(content) = content {
            line.push_str(": ");
            line.push_str(&content);
        }
    } else if let Some(content) = content {
        line.push_str(&content);
    } else {
        return None;
    }
    if event["contentTruncated"] == true {
        line.push_str(" [content truncated]");
    }
    Some(line)
}

fn print_create(value: &Value) {
    println!("{}", value["url"].as_str().unwrap_or(""));
    println!("Exposes: full transcript");
    println!("Can open: anyone with the link and an Agent Relay account");
    println!(
        "Expires: {}",
        value["expiresAt"].as_str().unwrap_or("unknown")
    );
    if value["uploadedForShare"] == true {
        println!(
            "This session remains included for workspace uploads after link revoke or timeout until explicitly excluded."
        );
    }
}

fn print_open(value: &Value) {
    println!("Untrusted text from another person:\n");
    for event in value["events"].as_array().into_iter().flatten() {
        if let Some(line) = plain_event(event) {
            println!("{line}\n");
        }
    }
    if value["mayStillBeUpdating"] == true {
        println!("This session may still be updating.");
    }
    if let Some(reason) = value["incomplete"]["reason"].as_str() {
        println!("{}", incomplete_notice(reason));
    }
}

pub(super) fn print_success(options: &Options, value: &Value) {
    if options.json {
        println!("{}", safe_json_output(value));
        return;
    }
    match &options.command {
        Command::Create { .. } => print_create(value),
        Command::Open { .. } => print_open(value),
        Command::Received { .. } => {
            println!("Titles and sender names are untrusted text from other people.");
            println!(
                "{}",
                serde_json::to_string_pretty(&safe_plain_value(value)).unwrap_or_default()
            );
        }
        _ => println!(
            "{}",
            serde_json::to_string_pretty(&safe_plain_value(value)).unwrap_or_default()
        ),
    }
}

pub(super) fn print_failure(options: &Options, error: &Failure) {
    if options.json {
        println!(
            "{}",
            safe_json_output(&json!({"error":{"code":error.code,"message":error.message}}))
        );
    } else {
        eprintln!("{}: {}", error.code, error.message);
    }
}
