//! The Skip panel: Skip, Agent Relay's lead, summarizes the page the person
//! is looking at on its own, points out what needs them and what it can help
//! with, and answers their questions about that page.
//!
//! The app describes the page (`SkipPage`: its title and what it shows as
//! text); the core asks Agent Relay Cloud's Skip chat (`skip/chat`, through
//! `cloud_chat::ask_once`) as the signed-in person, with the same briefing
//! about this computer's sessions that `chat.send` gives. Each page's
//! questions are a conversation of their own that the app keeps on screen;
//! the core saves none of it, and the saved Skip conversation is untouched.
//!
//! Off unless `AGENT_RELAY_SKIP_CHAT` is on, or the setting is when the
//! environment does not say.

use crate::contract::method;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::contract::{answer, NoParams};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Turns the panel on (`1`, `true`) or off (`0`, `false`) whatever the
/// setting says.
pub const ENVIRONMENT_KEY: &str = "AGENT_RELAY_SKIP_CHAT";
/// `<app data>/skip-panel.json`: `{"enabled": bool}`.
pub const SETTING_FILE: &str = "skip-panel.json";
/// Characters of the page used.
pub const PAGE_CHARS: usize = 10_000;
pub const TITLE_CHARS: usize = 300;
pub const QUESTION_CHARS: usize = 2_000;
/// Earlier turns sent with a question.
pub const TURNS: usize = 12;
pub const SUGGESTIONS: usize = 3;
const SUGGESTION_CHARS: usize = 200;
/// The last line of a reply that lists follow-up questions.
const SUGGESTIONS_PREFIX: &str = "SUGGESTIONS:";

/// What Skip is told the page is for.
pub const PAGE_PREAMBLE: &str = "I'm looking at this page in the Agent Relay desktop app. Use what is on it, together with what you know about my workspace and its agents, to help me.";

/// What Skip is asked when a page opens.
pub const SUMMARY_REQUEST: &str = "Summarize what's on this page in a few short bullet points. Point out anything that needs my attention or looks stuck, and say what you could help me with next. On the last line, write SUGGESTIONS: followed by up to three short follow-up questions I might ask you, separated by \" | \".";

/// Added to each question so the reply keeps offering next steps.
pub const QUESTION_SUFFIX: &str = "(Answer about this page. If it helps, end with a SUGGESTIONS: line as before.)";

#[derive(Default, Serialize, Deserialize)]
struct Setting {
    enabled: bool,
}

/// Whether the panel is on: the environment when it says, else the setting.
pub fn enabled(environment: Option<&str>, setting: bool) -> bool {
    match environment.map(|value| value.trim().to_ascii_lowercase()) {
        Some(value) if value == "1" || value == "true" => true,
        Some(value) if value == "0" || value == "false" => false,
        _ => setting,
    }
}

fn environment_decides(environment: Option<&str>) -> bool {
    enabled(environment, false) == enabled(environment, true)
        && environment.is_some_and(|value| !value.trim().is_empty())
}

pub struct SkipPanel {
    app_data_dir: PathBuf,
    environment: Option<String>,
}

impl SkipPanel {
    pub fn new(app_data_dir: &Path, environment: Option<String>) -> Self {
        Self {
            app_data_dir: app_data_dir.to_path_buf(),
            environment,
        }
    }

    fn setting_path(&self) -> PathBuf {
        self.app_data_dir.join(SETTING_FILE)
    }

    fn is_enabled(&self) -> bool {
        let setting = fs::read(self.setting_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Setting>(&bytes).ok())
            .unwrap_or_default();
        enabled(self.environment.as_deref(), setting.enabled)
    }

    pub fn state(&self) -> SkipPanelState {
        SkipPanelState {
            enabled: self.is_enabled(),
            enabled_by_environment: environment_decides(self.environment.as_deref()),
        }
    }

    pub fn set_enabled(&self, on: bool) -> Result<SkipPanelState, RpcError> {
        let failed = || RpcError::new(ErrorKind::StoreFailed, "The setting could not be saved.");
        let bytes = serde_json::to_vec(&Setting { enabled: on }).map_err(|_| failed())?;
        write_atomic(&self.setting_path(), &bytes).map_err(|_| failed())?;
        Ok(self.state())
    }

    /// The conversation `params` asks Skip for, when the panel is on and the
    /// question is one it takes.
    pub fn turns_for(&self, params: &SkipAskParams) -> Result<Vec<(String, String)>, RpcError> {
        if !self.is_enabled() {
            return Err(RpcError::new(ErrorKind::Refused, "The Skip panel is turned off."));
        }
        turns_for(params)
    }
}

/// The conversation sent for `params`: the page and the summary request,
/// then (for a question) the earlier turns and the question.
pub fn turns_for(params: &SkipAskParams) -> Result<Vec<(String, String)>, RpcError> {
    let title = prefix(params.page.title.trim(), TITLE_CHARS);
    let text = tail(params.page.text.trim(), PAGE_CHARS);
    if title.is_empty() && text.is_empty() {
        return Err(RpcError::invalid_params("There is nothing on this page to ask about."));
    }
    let opening = format!(
        "{PAGE_PREAMBLE}\n\nPage: {title}\n---\n{text}\n---\n\n{SUMMARY_REQUEST}"
    );
    let mut turns = vec![("user".to_string(), opening)];
    let Some(question) = params.question.as_deref().map(str::trim) else {
        return Ok(turns);
    };
    if question.is_empty() || question.chars().count() > QUESTION_CHARS {
        return Err(RpcError::invalid_params(
            "A question about this page is 1 to 2,000 characters.",
        ));
    }
    let earlier = &params.turns[params.turns.len().saturating_sub(TURNS)..];
    let mut expected = "assistant";
    for turn in earlier {
        // The conversation alternates; a turn out of step (or with a role
        // Skip does not take) is left out rather than sent as the person's.
        let role = turn.role.as_str();
        if role != expected || turn.content.trim().is_empty() {
            continue;
        }
        turns.push((role.to_string(), turn.content.clone()));
        expected = if role == "assistant" { "user" } else { "assistant" };
    }
    if expected == "assistant" {
        // The summary never came, or the last earlier turn is the person's
        // own, unanswered: Skip needs an answer before the new question.
        turns.push(("assistant".into(), "(No answer.)".into()));
    }
    turns.push(("user".into(), format!("{question}\n\n{QUESTION_SUFFIX}")));
    Ok(turns)
}

/// A reply without its `SUGGESTIONS:` line, and the suggestions in it.
pub fn answer_of(reply: &str) -> SkipAnswer {
    let mut lines: Vec<&str> = reply.trim_end().lines().collect();
    let mut suggestions = Vec::new();
    if let Some(index) = lines
        .iter()
        .rposition(|line| strip_marker(line).is_some())
        .filter(|&index| lines[index + 1..].iter().all(|l| l.trim().is_empty()))
    {
        let listed = strip_marker(lines[index]).unwrap_or_default();
        suggestions = listed
            .split('|')
            .map(|s| s.trim().trim_matches('"').trim())
            .filter(|s| !s.is_empty())
            .map(|s| prefix(s, SUGGESTION_CHARS))
            .take(SUGGESTIONS)
            .collect();
        lines.truncate(index);
    }
    SkipAnswer {
        message: lines.join("\n").trim_end().to_string(),
        suggestions,
    }
}

/// The text after a `SUGGESTIONS:` marker, which Skip may wrap in Markdown.
fn strip_marker(line: &str) -> Option<&str> {
    let line = line.trim().trim_start_matches(['*', '_', '-', ' ']);
    let head = line.get(..SUGGESTIONS_PREFIX.len())?;
    if !head.eq_ignore_ascii_case(SUGGESTIONS_PREFIX) {
        return None;
    }
    Some(line[SUGGESTIONS_PREFIX.len()..].trim_start_matches(['*', '_', ' ']).trim())
}

fn prefix(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

/// The last `chars` characters: a transcript's latest part matters most.
fn tail(text: &str, chars: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(chars)).collect()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

/// The panel for `core`, as its account keeps it.
pub fn for_core(core: &Arc<Core>) -> SkipPanel {
    let config = core.config();
    SkipPanel::new(&config.app_data_dir, config.env.get(ENVIRONMENT_KEY).cloned())
}

/// Answers `method`, or `None` when this module has no such method.
pub async fn call(
    core: &Arc<Core>,
    panel: &SkipPanel,
    method_name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    Some(match method_name {
        method::SkipPanelState::NAME => {
            answer::<method::SkipPanelState, _>(raw, |_: NoParams| async { Ok(panel.state()) }).await
        }
        method::SkipPanelSetEnabled::NAME => {
            answer::<method::SkipPanelSetEnabled, _>(raw, |p: SkipEnabledParams| async move {
                panel.set_enabled(p.enabled)
            })
            .await
        }
        method::SkipPanelAsk::NAME => {
            answer::<method::SkipPanelAsk, _>(raw, |p: SkipAskParams| async move {
                let turns = panel.turns_for(&p)?;
                let reply = crate::cloud_chat::ask_once(core, turns).await?;
                Ok(answer_of(&reply.message))
            })
            .await
        }
        _ => return None,
    })
}
