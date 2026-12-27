//! The Skip panel: Skip summarizes the page the person is looking at on its
//! own, points out what needs them and what it can help with, and answers
//! their questions about that page.
//!
//! The app describes the page (`SkipPage`: its title and what it shows as
//! text); the core asks the person's own Claude Code or Codex, run here
//! headlessly and answer-only (`local`). Nothing goes to Agent Relay Cloud
//! or over Agent Relay: with neither provider installed and signed in, the
//! state says so (`available` false) and the app hides Skip. Each page's
//! questions are a conversation of their own that the app keeps on screen;
//! the core saves none of it.
//!
//! On unless `AGENT_RELAY_SKIP_CHAT` is off, or the person turned it off
//! when the environment does not say, and only while a provider is
//! available.

use crate::contract::method;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::contract::{answer, NoParams};
use agent_relay_node::relay::daemon::{CallContext, Core};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod answers;
pub mod evidence;
pub mod local;
#[cfg(test)]
mod tests;
pub mod voice;
mod workspace_evidence;

use local::Local;

/// Turns the panel on (`1`, `true`) or off (`0`, `false`) whatever the
/// setting says.
pub const ENVIRONMENT_KEY: &str = "AGENT_RELAY_SKIP_CHAT";
/// `<app data>/skip-panel.json`: `{"enabled": bool}`.
pub const SETTING_FILE: &str = "skip-panel.json";
/// Characters of the page used.
/// Enough for a page or a chosen context plus Skip's session evidence
/// (`evidence::TEXT_CHARS`), which the app sends last so it is kept whole.
pub const PAGE_CHARS: usize = 32_000;
pub const TITLE_CHARS: usize = 300;
pub const QUESTION_CHARS: usize = 2_000;
/// Earlier turns sent with a question.
pub const TURNS: usize = 12;
pub const SUGGESTIONS: usize = 3;
const SUGGESTION_CHARS: usize = 200;
/// The last line of a reply that lists follow-up questions.
const SUGGESTIONS_PREFIX: &str = "SUGGESTIONS:";

/// What Skip is told the page is for.
pub const PAGE_PREAMBLE: &str = "I'm using the Agent Relay desktop app. Use the supplied context, including any session evidence and its coverage limits, to help me.";

/// What Skip is asked when a page opens.
pub const SUMMARY_REQUEST: &str = "Summarize what's on this page in a few short bullet points. Point out anything that needs my attention or looks stuck, and say what you could help me with next. On the last line, write SUGGESTIONS: followed by up to three short follow-up questions I might ask you, separated by \" | \".";

/// Added to each question for an answer-only reply with optional next questions.
pub const QUESTION_SUFFIX: &str = "(Use the supplied context and earlier conversation. Do not operate the app or emit action commands. When referring to a session, cite its handle in square brackets exactly as the page gives it, such as [S3], or its exact [id: ...] where the page lists ids, so the person can open it. Never invent a handle or an ID. If it helps, end with a SUGGESTIONS: line as before.)";

/// Added instead to a question spoken on a call: the answer is said aloud,
/// so it is asked for in a sentence or two rather than as a panel answer.
pub const SPOKEN_SUFFIX: &str = "(I asked this out loud on a call, and your answer will be spoken. Use the supplied context and earlier conversation to answer in one or two short sentences, as you would say them: no lists, no Markdown, no links, no SUGGESTIONS: line or action commands. Explain any navigation in words; do not operate the app.)";

/// What Skip is told it can do in the app. The core takes only these
/// (`action_of`); the app runs them.
pub const APP_CONTROL: &str = "You can also operate this app for me. When I ask you to go somewhere or show me something, or when it would clearly help, add a line before SUGGESTIONS: that starts with ACTIONS: followed by a JSON array of at most three of these, nothing else: {\"do\":\"open_sessions\"}, {\"do\":\"open_session\",\"session_id\":\"<an id from the page>\"}, {\"do\":\"search_sessions\",\"query\":\"<words>\"}, {\"do\":\"open_settings\",\"pane\":\"general|tools|opening|relay|sharing|account|about|diagnostics\"}, {\"do\":\"session_details\",\"show\":true}, {\"do\":\"panel\",\"layout\":\"collapsed|expanded|full_window\"}. Each may have a short \"label\" saying what it opens.";

pub const ACTIONS: usize = 3;
const ACTIONS_PREFIX: &str = "ACTIONS:";
const LABEL_CHARS: usize = 80;
const QUERY_CHARS: usize = 200;
const ID_CHARS: usize = 300;
const PANES: [&str; 8] = [
    "general", "tools", "opening", "relay", "sharing", "account", "about", "diagnostics",
];
const LAYOUTS: [&str; 3] = ["collapsed", "expanded", "full_window"];

#[derive(Serialize, Deserialize)]
struct Setting {
    #[serde(default = "on")]
    enabled: bool,
}

fn on() -> bool {
    true
}

/// No saved setting is on.
impl Default for Setting {
    fn default() -> Self {
        Self { enabled: true }
    }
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
    local: Local,
}

impl SkipPanel {
    /// The panel kept in `app_data_dir`, `environment` being
    /// `AGENT_RELAY_SKIP_CHAT`'s value, answering with `local`.
    pub fn new(app_data_dir: &Path, environment: Option<String>, local: Local) -> Self {
        Self {
            app_data_dir: app_data_dir.to_path_buf(),
            environment,
            local,
        }
    }

    fn setting_path(&self) -> PathBuf {
        self.app_data_dir.join(SETTING_FILE)
    }

    /// The setting, or the environment when it says.
    fn is_enabled(&self) -> bool {
        let setting = fs::read(self.setting_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Setting>(&bytes).ok())
            .unwrap_or_default();
        enabled(self.environment.as_deref(), setting.enabled)
    }

    /// Whether the panel is on and which provider answers: each provider
    /// is checked, or its check from the last minute reused.
    pub async fn state(&self) -> SkipPanelState {
        self.local.availability().await.state(
            self.is_enabled(),
            environment_decides(self.environment.as_deref()),
        )
    }

    pub async fn set_enabled(&self, on: bool) -> Result<SkipPanelState, RpcError> {
        let failed = || RpcError::new(ErrorKind::StoreFailed, "The setting could not be saved.");
        let bytes = serde_json::to_vec(&Setting { enabled: on }).map_err(|_| failed())?;
        write_atomic(&self.setting_path(), &bytes).map_err(|_| failed())?;
        Ok(self.state().await)
    }

    /// The conversation `params` asks Skip for, when the panel is on and the
    /// question is one it takes.
    pub fn turns_for(&self, params: &SkipAskParams) -> Result<Vec<(String, String)>, RpcError> {
        if !self.is_enabled() {
            return Err(RpcError::new(ErrorKind::Refused, "The Orchestrator is turned off."));
        }
        turns_for(params)
    }

    /// The provider that answers now, or why none can.
    pub(crate) async fn provider(&self) -> Result<local::ProviderStatus, RpcError> {
        let availability = self.local.availability().await;
        match availability.chosen() {
            Some(status) => Ok(status.clone()),
            None => Err(availability
                .unavailable()
                .unwrap_or_else(|| RpcError::new(ErrorKind::Refused, "The Orchestrator is unavailable."))),
        }
    }

    /// Skip's whole answer to `params`, asked as a question `owner`'s
    /// connection holds, so it stops as a streamed one does.
    pub(crate) async fn ask(
        &self,
        owner: answers::Owner,
        params: &SkipAskParams,
    ) -> Result<SkipAnswer, RpcError> {
        let question = self.ask_stream(owner, params).await?;
        let mut seen = 0;
        loop {
            let read = SkipAskReadParams {
                id: question.id.clone(),
                seen,
            };
            let progress = answers::read(owner, &read).await?;
            if let Some(answer) = progress.answer {
                return Ok(answer);
            }
            seen = progress.seq;
        }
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
    let opening = format!("{PAGE_PREAMBLE}\n\nContext: {title}\n---\n{text}\n---");
    let opening = if params.question.is_none() || params.turns.first().is_some_and(|turn| turn.role == "assistant") {
        format!("{opening}\n\n{SUMMARY_REQUEST}")
    } else {
        opening
    };
    let mut turns = vec![("user".to_string(), opening)];
    let Some(question) = params.question.as_deref().map(str::trim) else {
        return Ok(turns);
    };
    if question.is_empty() || question.chars().count() > QUESTION_CHARS {
        return Err(RpcError::invalid_params(
            "A question about this page is 1 to 2,000 characters.",
        ));
    }
    append_earlier_turns(&mut turns, &params.turns);
    let suffix = if params.spoken { SPOKEN_SUFFIX } else { QUESTION_SUFFIX };
    turns.push(("user".into(), format!("{question}\n\n{suffix}")));
    Ok(turns)
}

fn append_earlier_turns(turns: &mut Vec<(String, String)>, history: &[SkipTurn]) {
    let mut expected = "assistant";
    let earlier: Vec<&SkipTurn> = window(history).collect();
    let unsummarized = history.first().is_some_and(|turn| turn.role == "user");
    if unsummarized && earlier.first().is_some_and(|turn| turn.role == "user") {
        // No summary came before the person's first question: a
        // placeholder stands in for it, so that question and its answer
        // are sent as the pair they are.
        turns.push(("assistant".into(), "(No summary.)".into()));
        expected = "user";
    }
    for turn in earlier {
        // The conversation alternates. A later question with no answer
        // before it gets a placeholder answer so it is kept; any other turn
        // out of step, or with a role Skip does not take, is left out rather
        // than sent as the person's.
        let role = turn.role.as_str();
        if turn.content.trim().is_empty() {
            continue;
        }
        if role == "user" && expected == "assistant" {
            turns.push(("assistant".into(), "(No answer.)".into()));
            expected = "user";
        }
        if role != expected {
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
}

/// The earlier turns sent: the page's summary when it opens them, then the
/// latest whole exchanges, `TURNS` in all, so a long conversation keeps
/// what the questions build on.
fn window(turns: &[SkipTurn]) -> impl Iterator<Item = &SkipTurn> {
    let (summary, rest) = match turns.split_first() {
        Some((first, rest)) if first.role == "assistant" => (Some(first), rest),
        _ => (None, turns),
    };
    let mut start = rest.len().saturating_sub(TURNS - usize::from(summary.is_some()));
    if rest.get(start).is_some_and(|turn| turn.role != "user") {
        start += 1;
    }
    summary.into_iter().chain(&rest[start..])
}

/// A reply without its trailing `ACTIONS:` and `SUGGESTIONS:` lines, and
/// what they listed: suggestions as questions, actions only those the app
/// takes, each checked.
pub fn answer_of(reply: &str) -> SkipAnswer {
    let mut lines: Vec<&str> = reply.trim_end().lines().collect();
    let mut suggestions = Vec::new();
    let mut actions = Vec::new();
    while let Some(last) = lines.last() {
        if last.trim().is_empty() {
            lines.pop();
        } else if let Some(listed) = after_marker(last, SUGGESTIONS_PREFIX) {
            suggestions = listed
                .split('|')
                .map(|s| s.trim().trim_matches('"').trim())
                .filter(|s| !s.is_empty())
                .map(|s| prefix(s, SUGGESTION_CHARS))
                .take(SUGGESTIONS)
                .collect();
            lines.pop();
        } else if let Some(listed) = after_marker(last, ACTIONS_PREFIX) {
            actions = serde_json::from_str::<Vec<Value>>(listed.trim_matches('`'))
                .unwrap_or_default()
                .iter()
                .filter_map(action_of)
                .take(ACTIONS)
                .collect();
            lines.pop();
        } else {
            break;
        }
    }
    SkipAnswer {
        message: lines.join("\n").trim_end().to_string(),
        suggestions,
        actions,
    }
}

/// One action Skip listed, when it is one the app takes with values it can.
pub fn action_of(value: &Value) -> Option<SkipAppAction> {
    let text = |key: &str, most: usize| {
        value[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control))
            .map(str::to_string)
    };
    let label = text("label", LABEL_CHARS);
    let mut action = SkipAppAction {
        kind: SkipAppActionKind::OpenSessions,
        label,
        session_id: None,
        query: None,
        pane: None,
        show: None,
        layout: None,
    };
    match value["do"].as_str()? {
        "open_sessions" => {}
        "open_session" => {
            action.kind = SkipAppActionKind::OpenSession;
            action.session_id = Some(text("session_id", ID_CHARS)?);
        }
        "search_sessions" => {
            action.kind = SkipAppActionKind::SearchSessions;
            action.query = Some(text("query", QUERY_CHARS)?);
        }
        "open_settings" => {
            action.kind = SkipAppActionKind::OpenSettings;
            action.pane = Some(text("pane", 20).filter(|p| PANES.contains(&p.as_str()))?);
        }
        "session_details" => {
            action.kind = SkipAppActionKind::SessionDetails;
            action.show = Some(value["show"].as_bool()?);
        }
        "panel" => {
            action.kind = SkipAppActionKind::Panel;
            action.layout = Some(text("layout", 20).filter(|l| LAYOUTS.contains(&l.as_str()))?);
        }
        _ => return None,
    }
    Some(action)
}

/// The text after `marker` at the start of `line`, which Skip may wrap in
/// Markdown.
fn after_marker<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let line = line.trim().trim_start_matches(['*', '_', '-', ' ']);
    let head = line.get(..marker.len())?;
    if !head.eq_ignore_ascii_case(marker) {
        return None;
    }
    Some(line[marker.len()..].trim_start_matches(['*', '_', ' ']).trim())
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

/// One session as the index has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Digest {
    /// `source:session_id`.
    pub key: String,
    pub source: String,
    pub title: String,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    pub asked: Option<String>,
    pub outcome: Option<String>,
    pub running: bool,
    pub machine: Option<String>,
    pub activity: Option<String>,
}

pub(in crate::skip_panel) fn in_period(params: &SkipEvidenceParams, ms: i64) -> bool {
    ms >= params.since_ms && params.until_ms.is_none_or(|until| ms <= until)
}

/// The catalog supplies outcomes, even for sessions that are no longer open.
/// Discovery adds sessions the catalog has not indexed.
pub(in crate::skip_panel) fn merge(
    params: &SkipEvidenceParams,
    index: Vec<Digest>,
    local: Vec<agent_relay_node::relay::contract::agents::LocalSession>,
    workspace: Vec<Digest>,
) -> (Vec<Digest>, HashSet<String>) {
    let mut by_key: HashMap<_, _> = index.into_iter().map(|digest| (digest.key.clone(), digest)).collect();
    let mut running = HashSet::new();
    let visible: HashSet<_> = params.titles.iter().map(|row| row.key.as_str()).collect();
    for session in local {
        let key = session.upload_key().unwrap_or_else(|| session.target.key());
        if session.running.unwrap_or(session.live) {
            running.insert(key.clone());
        }
        // Discovery is broader than the rows shown by the app after a reset.
        if visible.contains(key.as_str()) && session.updated_at_ms.is_some_and(|ms| in_period(params, ms)) {
            by_key.entry(key.clone()).or_insert_with(|| Digest {
                key,
                source: session.target.kind.source().into(),
                title: session.title,
                project: session.project,
                last_ms: session.updated_at_ms,
                ..Digest::default()
            });
        }
    }
    for shared in workspace {
        match by_key.entry(shared.key.clone()) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let local = entry.get_mut();
                if shared.outcome.is_some() && (local.outcome.is_none() || shared.last_ms >= local.last_ms) {
                    local.outcome = shared.outcome;
                }
                local.last_ms = local.last_ms.max(shared.last_ms);
            }
            std::collections::hash_map::Entry::Vacant(entry) => { entry.insert(shared); }
        }
    }
    let mut digests: Vec<_> = by_key.into_values().collect();
    digests.sort_by(|a, b| b.last_ms.cmp(&a.last_ms).then_with(|| a.key.cmp(&b.key)));
    (digests, running)
}

#[derive(Clone, Copy)]
pub(in crate::skip_panel) struct Coverage {
    pub index: bool,
    pub workspace: bool,
}

/// Most entries a list in `SkipEvidenceParams` may carry.
const EVIDENCE_ENTRIES: usize = 20_000;

/// Skip's evidence for a question about work in a period, from the local
/// index and authorized workspace history; refused while the panel is off.
async fn gather(
    core: &Arc<Core>,
    panel: &SkipPanel,
    uploader: &Arc<crate::history::uploader::Uploader>,
    params: SkipEvidenceParams,
) -> Result<SkipEvidence, RpcError> {
    if !panel.is_enabled() {
        return Err(RpcError::new(ErrorKind::Refused, "The Orchestrator is turned off."));
    }
    let too_many = params.hidden.len() > EVIDENCE_ENTRIES
        || params.keys.as_ref().is_some_and(|k| k.len() > EVIDENCE_ENTRIES)
        || params.handles.len() > EVIDENCE_ENTRIES
        || params.titles.len() > EVIDENCE_ENTRIES
        || params.tasks.len() > 200;
    if too_many || params.period.chars().count() > 80 {
        return Err(RpcError::invalid_params("That evidence request is too large."));
    }
    let started = std::time::Instant::now();
    let home = core.config().home.clone();
    let budget = std::time::Duration::from_secs(4);
    let (local, index, workspace) = tokio::join!(
        tokio::time::timeout(budget, agent_relay_node::relay::local_methods::sessions_list(core)),
        tokio::time::timeout(budget, uploader.skip_digests(home, params.since_ms, params.until_ms)),
        workspace_evidence::read(core, &params),
    );
    let index = index.ok().and_then(Result::ok);
    let coverage = evidence::Coverage {
        index: index.is_some(),
        workspace: workspace.complete,
    };
    let (digests, running) = evidence::merge(
        &params,
        index.unwrap_or_default(),
        local.map(|local| local.sessions).unwrap_or_default(),
        workspace.digests,
    );
    Ok(evidence::evidence_with_coverage(
        &params, digests, &running, started, coverage,
    ))
}

/// The panel for `core`, as its account keeps it.
pub(crate) fn for_core(core: &Arc<Core>) -> SkipPanel {
    let config = core.config();
    let local = Local::new(config.env.clone(), &config.home, &config.app_data_dir);
    SkipPanel::new(&config.app_data_dir, config.env.get(ENVIRONMENT_KEY).cloned(), local)
}

/// The methods that run the person's provider, on their sign-in: the app
/// asks them, never an agent session.
const ASKS: [&str; 3] = [
    method::SkipPanelAsk::NAME,
    method::SkipPanelAskStream::NAME,
    // The person's session outcomes are theirs to read in the app.
    method::SkipPanelEvidence::NAME,
];

/// Refuses a question from inside an agent session on this computer, as the
/// core refuses the person's other controls (`person_guard`): an agent
/// cannot spend the person's Claude Code or Codex through Skip. A guard,
/// not a boundary: it stops what the session directory places inside an
/// agent session.
async fn admit_person(core: &Arc<Core>, context: &CallContext) -> Result<(), RpcError> {
    agent_relay_node::relay::person_guard::admit_person_control(core, context)
        .await
        .map_err(|_| {
            RpcError::new(
                ErrorKind::Refused,
                "The Orchestrator answers the person in the Agent Relay app. This call comes from inside an agent session on this computer, so it is refused.",
            )
        })
}

/// Answers `method`, or `None` when this module has no such method.
pub(crate) async fn call(
    core: &Arc<Core>,
    context: &CallContext,
    owner: answers::Owner,
    panel: &SkipPanel,
    uploader: &Arc<crate::history::uploader::Uploader>,
    method_name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if ASKS.contains(&method_name) {
        if let Err(refused) = admit_person(core, context).await {
            return Some(Err(refused));
        }
    }
    Some(match method_name {
        method::SkipPanelState::NAME => {
            answer::<method::SkipPanelState, _>(raw, |_: NoParams| async { Ok(panel.state().await) })
                .await
        }
        method::SkipPanelSetEnabled::NAME => {
            answer::<method::SkipPanelSetEnabled, _>(raw, |p: SkipEnabledParams| async move {
                panel.set_enabled(p.enabled).await
            })
            .await
        }
        method::SkipPanelAsk::NAME => {
            answer::<method::SkipPanelAsk, _>(raw, |p: SkipAskParams| async move {
                panel.ask(owner, &p).await
            })
            .await
        }
        method::SkipPanelAskStream::NAME => {
            answer::<method::SkipPanelAskStream, _>(raw, |p: SkipAskParams| async move {
                panel.ask_stream(owner, &p).await
            })
            .await
        }
        method::SkipPanelAskRead::NAME => {
            answer::<method::SkipPanelAskRead, _>(raw, |p: SkipAskReadParams| async move {
                answers::read(owner, &p).await
            })
            .await
        }
        method::SkipPanelAskCancel::NAME => {
            answer::<method::SkipPanelAskCancel, _>(raw, |p: SkipAskCancelParams| async move {
                Ok(answers::cancel(owner, &p))
            })
            .await
        }
        method::SkipPanelEvidence::NAME => {
            answer::<method::SkipPanelEvidence, _>(raw, |p: SkipEvidenceParams| async move {
                gather(core, panel, uploader, p).await
            })
            .await
        }
        method::SkipPanelVoiceState::NAME => {
            answer::<method::SkipPanelVoiceState, _>(raw, |_: NoParams| async {
                Ok(panel.voice_state().await)
            })
            .await
        }
        method::SkipPanelVoiceStart::NAME => {
            answer::<method::SkipPanelVoiceStart, _>(raw, |p: SkipVoiceStartParams| async move {
                panel.voice_start(&p)
            })
            .await
        }
        method::SkipPanelVoiceUsage::NAME => {
            answer::<method::SkipPanelVoiceUsage, _>(raw, |p: SkipVoiceUsageParams| async move {
                panel.voice_usage(&p)
            })
            .await
        }
        _ => return None,
    })
}
