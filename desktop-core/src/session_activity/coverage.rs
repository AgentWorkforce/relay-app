//! Which harnesses `sessions.activity` can report on, and from what: one
//! entry per session history source and per remote one. A harness with no
//! entry in `states` has no record this build can read, and a session of it
//! the core lists reads `running`; that is said here once instead of on
//! every session.

use super::SessionActivityState;
use agent_relay_node::relay::contract::{Method, NoParams};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What one harness's records can say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionActivitySource {
    /// The session history source (`claude`, `cursor`, …) or the remote
    /// one (`devin-cloud`, `claude-web`, `cursor-cloud`, …).
    pub source: String,
    /// How its sessions are keyed in `sessions.activity`: `target` (a
    /// session the core finds running), `history` (`SOURCE:SESSION_ID`),
    /// both, or neither.
    pub keyed_by: Vec<String>,
    /// The states its records can tell apart. Empty: nothing is read.
    pub states: Vec<SessionActivityState>,
    /// The record read, or why none is.
    pub signal: String,
}

/// `sessions.activity.coverage`'s result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionActivityCoverage {
    pub sources: Vec<SessionActivitySource>,
}

/// Which harnesses live activity covers.
pub struct SessionsActivityCoverage;

impl Method for SessionsActivityCoverage {
    const NAME: &'static str = "sessions.activity.coverage";
    type Params = NoParams;
    type Result = SessionActivityCoverage;
}

use SessionActivityState::{Idle, Thinking, Tool, WaitingForYou};

const TARGET: &[&str] = &["target"];
const HISTORY: &[&str] = &["history"];
const BOTH: &[&str] = &["target", "history"];
const NEITHER: &[&str] = &[];
const ALL: &[SessionActivityState] = &[Thinking, Tool, WaitingForYou, Idle];
const TURN: &[SessionActivityState] = &[Thinking, Tool, Idle];
const NONE: &[SessionActivityState] = &[];

const NO_STORE: &str = "Session history reads its transcripts; no reader here. Its sessions are not \
     found running by the core, so a transcript that stops mid-turn cannot be told from a process that died.";

/// Source, how it is keyed, the states it tells apart, and the record.
const SOURCES: &[(&str, &[&str], &[SessionActivityState], &str)] = &[
    ("claude", TARGET, ALL, "Claude Code's session registry (status, waitingFor) and the transcript's open tool calls; the Claude desktop app's sessions are Claude Code sessions and read the same way."),
    ("codex", TARGET, TURN, "The rollout's running turn and open calls, and the threads table. An approval prompt is held by Codex's app server and written nowhere, so it reads as a running tool."),
    ("cursor", BOTH, ALL, "The editor's composerHeaders row (run marker, pending decisions, pending plan) and, for a running conversation, the turn Agent Relay's hooks record. Thinking and tool trail the editor's saves by up to a minute."),
    ("grok", TARGET, ALL, "events.jsonl turn, tool and permission events, with summary.json, signals.json and plan_mode.json."),
    ("opencode", TARGET, &[Thinking, Idle], "The session_v2 row's time_busy and time_idle. Tools, permission prompts and questions are not in the database."),
    ("muse", TARGET, TURN, "session.jsonl run events. No prompt waiting for the person is recorded."),
    ("devin", NEITHER, NONE, "Devin's sessions.db records no turn or prompt state; a session Agent Relay spawned answers a status request only to the core that spawned it."),
    ("pi", TARGET, TURN, "The session file's messages (stopReason, toolCall, toolResult). No prompt waiting for the person is recorded."),
    ("omp", TARGET, TURN, "The session file's messages (stopReason, toolCall, toolResult). No prompt waiting for the person is recorded."),
    ("hermes", NEITHER, NONE, "Only a run Agent Relay started has a status, from Hermes's own API, which the core holds."),
    ("antigravity", HISTORY, ALL, "conversation_summaries.db run status and each running conversation's steps table, while its language server lives. Idle trails the end of a turn by up to about a minute."),
    ("copilot", TARGET, TURN, "events.jsonl turn and tool events. No prompt waiting for the person is recorded."),
    ("openclaw", NEITHER, NONE, "Whether a run is active is the local Gateway's answer, which the core holds; nothing is read from its database."),
    ("claude-cowork", NEITHER, NONE, NO_STORE),
    ("aside", NEITHER, NONE, NO_STORE),
    ("qwen-code", NEITHER, NONE, NO_STORE),
    ("kimi", NEITHER, NONE, NO_STORE),
    ("cline", NEITHER, NONE, NO_STORE),
    ("codebuddy", NEITHER, NONE, NO_STORE),
    ("cortex", NEITHER, NONE, NO_STORE),
    ("deepagents", NEITHER, NONE, NO_STORE),
    ("droid", NEITHER, NONE, NO_STORE),
    ("goose", NEITHER, NONE, NO_STORE),
    ("junie", NEITHER, NONE, NO_STORE),
    ("kilo", NEITHER, NONE, NO_STORE),
    ("mistral-vibe", NEITHER, NONE, NO_STORE),
    ("qoder", NEITHER, NONE, NO_STORE),
    ("vtcode", NEITHER, NONE, NO_STORE),
    ("grok-bot", NEITHER, NONE, "Its replica files record permission asks and a streaming flag whose live values this build has not established."),
    ("capy", NEITHER, NONE, "Remote: its thread's status is Agent Relay Cloud's answer (capy.threads.get), not a local record."),
    ("claude-web", NEITHER, NONE, "Remote: Claude Code on the web records no turn state on this computer."),
    ("devin-cloud", NEITHER, NONE, "Remote: Devin's API reports a status only when asked; none is kept on this computer."),
    ("cursor-cloud", NEITHER, NONE, "Remote: ACTIVE, IDLE or ARCHIVED is Agent Relay Cloud's answer (cursor_cloud.agents.list), not a local record."),
    ("replicas", NEITHER, NONE, "Remote: its status is Agent Relay Cloud's answer (replicas.spawn.get), not a local record."),
    ("amp", NEITHER, NONE, "Remote: a bound Amp thread is listed by Agent Relay Cloud; nothing local is read."),
];

pub fn all() -> SessionActivityCoverage {
    SessionActivityCoverage {
        sources: SOURCES
            .iter()
            .map(|(source, keyed_by, states, signal)| SessionActivitySource {
                source: source.to_string(),
                keyed_by: keyed_by.iter().map(|key| key.to_string()).collect(),
                states: states.to_vec(),
                signal: signal.to_string(),
            })
            .collect(),
    }
}
