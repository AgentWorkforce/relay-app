//! A run's output as the provider writes it: Claude Code's `stream-json`
//! events or Codex's `exec --json` events, told as [`Progress`] and ended
//! with the whole answer or why there is none.

use super::*;

/// A run's output, read line by line as the provider writes it.
pub(crate) struct Reader {
    provider: Provider,
    /// Claude: the answer's text so far; whether any came as it was written.
    text: String,
    streamed: bool,
    /// Claude's `result`: its text, or its error.
    result: Option<Result<String, String>>,
    /// Codex: each agent message's text so far, in order.
    messages: Vec<(String, String)>,
    /// Codex: at least one agent message completed.
    completed: bool,
    /// Codex: why its turn failed, and its latest error.
    failed: Option<String>,
    error: Option<String>,
}

impl Reader {
    pub(crate) fn new(provider: Provider) -> Reader {
        Reader {
            provider,
            text: String::new(),
            streamed: false,
            result: None,
            messages: Vec::new(),
            completed: false,
            failed: None,
            error: None,
        }
    }

    pub(crate) fn line(&mut self, line: &str, progress: &dyn Fn(Progress)) {
        let Ok(event) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        match self.provider {
            Provider::Claude => self.claude(&event, progress),
            Provider::Codex => self.codex(&event, progress),
        }
    }

    fn claude(&mut self, event: &Value, progress: &dyn Fn(Progress)) {
        // Only the answer's own events: none from inside a tool call.
        if !event["parent_tool_use_id"].is_null() {
            return;
        }
        match event["type"].as_str() {
            Some("stream_event") => self.claude_part(&event["event"], progress),
            // A Claude Code that does not write the answer as it goes.
            Some("assistant") if !self.streamed => self.claude_whole(&event["message"], progress),
            Some("result") => self.result = Some(claude_result(event)),
            _ => {}
        }
    }

    /// One part of the answer as it is written: its text, or a tool started.
    fn claude_part(&mut self, inner: &Value, progress: &dyn Fn(Progress)) {
        let delta = &inner["delta"];
        if inner["type"] == "content_block_delta" && delta["type"] == "text_delta" {
            let Some(text) = delta["text"].as_str().filter(|t| !t.is_empty()) else {
                return;
            };
            self.streamed = true;
            self.text.push_str(text);
            progress(Progress::Text(text.to_string()));
            return;
        }
        let block = &inner["content_block"];
        if inner["type"] == "content_block_start" && block["type"] == "tool_use" {
            if let Some(tool) = block["name"].as_str() {
                progress(Progress::Tool(tool.to_string()));
            }
        }
    }

    /// A whole message's text, from a Claude Code that writes no parts.
    fn claude_whole(&mut self, message: &Value, progress: &dyn Fn(Progress)) {
        let blocks = message["content"].as_array().into_iter().flatten();
        for text in blocks
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
        {
            self.text.push_str(text);
            progress(Progress::Text(text.to_string()));
        }
    }

    fn codex(&mut self, event: &Value, progress: &dyn Fn(Progress)) {
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "item.started" | "item.updated" | "item.completed" => {
                let item = &event["item"];
                match item["type"].as_str().unwrap_or_default() {
                    "agent_message" => {
                        let id = item["id"].as_str().unwrap_or_default().to_string();
                        let text = item["text"].as_str().unwrap_or_default();
                        let at = match self.messages.iter().position(|(known, _)| *known == id) {
                            Some(at) => at,
                            None => {
                                self.messages.push((id, String::new()));
                                self.messages.len() - 1
                            }
                        };
                        let said = &self.messages[at].1;
                        if said.is_empty()
                            && !text.is_empty()
                            && self.messages[..at]
                                .iter()
                                .any(|(_, earlier)| !earlier.is_empty())
                        {
                            progress(Progress::Text("\n\n".into()));
                        }
                        if let Some(more) =
                            text.strip_prefix(said.as_str()).filter(|m| !m.is_empty())
                        {
                            progress(Progress::Text(more.to_string()));
                        }
                        // A completed item may correct a streamed prefix. Keep
                        // its current whole text for the authoritative reply.
                        if !text.is_empty() {
                            self.messages[at].1 = text.to_string();
                        }
                        if kind == "item.completed" {
                            self.completed = true;
                        }
                    }
                    "command_execution" if kind == "item.started" => {
                        let command = item["command"].as_str().unwrap_or("a command");
                        progress(Progress::Tool(command.chars().take(80).collect()));
                    }
                    "mcp_tool_call" if kind == "item.started" => {
                        let tool = item["tool"].as_str().unwrap_or("a tool");
                        progress(Progress::Tool(tool.to_string()));
                    }
                    "web_search" if kind == "item.started" => {
                        progress(Progress::Tool("web search".into()));
                    }
                    _ => {}
                }
            }
            "turn.failed" => {
                let message = event["error"]["message"]
                    .as_str()
                    .unwrap_or("its turn failed");
                self.failed = Some(plain(message));
            }
            "error" => {
                if let Some(message) = event["message"].as_str() {
                    self.error = Some(plain(message));
                }
            }
            _ => {}
        }
    }

    /// The whole answer once the run has ended, or why there is none.
    pub(crate) fn finish(&mut self, finished: &Finished) -> Result<String, String> {
        let stderr = || {
            let text = plain(&finished.stderr);
            if text.is_empty() {
                "it stopped without answering.".to_string()
            } else {
                text
            }
        };
        match self.provider {
            Provider::Claude => match self.result.take() {
                Some(Ok(text)) if !text.trim().is_empty() => Ok(text),
                Some(Ok(_)) if !self.text.trim().is_empty() => Ok(std::mem::take(&mut self.text)),
                Some(Ok(_)) => Err("its answer was empty.".to_string()),
                Some(Err(why)) => Err(why),
                None => Err(stderr()),
            },
            Provider::Codex => {
                if let Some(why) = self.failed.take() {
                    return Err(why);
                }
                let answer = self
                    .messages
                    .iter()
                    .map(|(_, text)| text.as_str())
                    .filter(|text| !text.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if finished.success && self.completed && !answer.is_empty() {
                    Ok(answer)
                } else {
                    Err(self.error.take().unwrap_or_else(stderr))
                }
            }
        }
    }
}

/// Claude Code's `result` event: its answer, or why it failed in its own
/// words.
fn claude_result(event: &Value) -> Result<String, String> {
    let text = event["result"].as_str().unwrap_or_default().to_string();
    let failed = event["is_error"] == Value::Bool(true)
        || event["subtype"].as_str().is_some_and(|s| s != "success");
    if !failed {
        return Ok(text);
    }
    if !text.trim().is_empty() {
        return Err(plain(&text));
    }
    let errors: Vec<&str> = event["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !errors.is_empty() {
        return Err(plain(&errors.join(" ")));
    }
    Err(plain(event["subtype"].as_str().unwrap_or("error")))
}
