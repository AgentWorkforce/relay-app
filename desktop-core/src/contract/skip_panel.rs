//! The Skip panel: Skip summarizes the page the person is looking at and
//! answers questions about it (`crate::skip_panel`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether the panel is on, and what answers in it.
///
/// Skip answers on the person's own Claude Code or Codex, run here
/// headlessly. The app shows Skip only when `enabled` and `available` are
/// both true, `backend` is `local_provider` and `provider` is `claude` or
/// `codex`: an older core, which has none of these, leaves it hidden.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipPanelState {
    /// The setting (or `AGENT_RELAY_SKIP_CHAT`) is on and `available`.
    pub enabled: bool,
    /// `AGENT_RELAY_SKIP_CHAT` decides, so the setting cannot change it.
    pub enabled_by_environment: bool,
    /// A provider is installed here and signed in, as its own command line
    /// reports without asking anything.
    #[serde(default)]
    pub available: bool,
    /// What answers: `local_provider`, the person's own command line here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// The provider Skip asks: `claude` or `codex`; none when neither is
    /// available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipEnabledParams {
    pub enabled: bool,
}

/// What the window shows, as the app describes it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipPage {
    /// The page's name, such as "Sessions" or a session's title.
    pub title: String,
    /// What is on it, as plain text: the listed sessions, or the latest
    /// part of the open transcript, or the session evidence
    /// (`skip_panel.evidence`) last. At most 32,000 characters are used: the
    /// latest ones.
    pub text: String,
}

/// One earlier turn about the same page: Skip's summary or answer
/// (`assistant`) or the person's question (`user`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipTurn {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipAskParams {
    pub page: SkipPage,
    /// Earlier turns about this page, oldest first; the summary is first.
    #[serde(default)]
    pub turns: Vec<SkipTurn>,
    /// The person's question, 1–2,000 characters; none asks for the page's
    /// summary.
    pub question: Option<String>,
    /// The question was spoken on a call: Skip answers in a sentence or two
    /// as it would say them, instead of a full panel answer.
    #[serde(default)]
    pub spoken: bool,
}

/// Skip's reply about the page.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipAnswer {
    /// Markdown.
    pub message: String,
    /// Up to three follow-up questions Skip suggests.
    pub suggestions: Vec<String>,
    /// Up to three things Skip does in the app, each one the core checked.
    pub actions: Vec<SkipAppAction>,
}

/// Something Skip can do in the app: navigation only, nothing that changes
/// data or sends anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "open_sessions"))]
pub enum SkipAppActionKind {
    /// The sessions list.
    OpenSessions,
    /// One session's transcript (`session_id`).
    OpenSession,
    /// The sessions list searched for `query`.
    SearchSessions,
    /// A Settings pane (`pane`).
    OpenSettings,
    /// The open session's details beside it (`show`).
    SessionDetails,
    /// The Skip panel collapsed, expanded or filling the window (`layout`).
    Panel,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipAppAction {
    pub kind: SkipAppActionKind,
    /// What the button says: Skip's words, else the app's.
    pub label: Option<String>,
    pub session_id: Option<String>,
    pub query: Option<String>,
    /// `general`, `tools`, `opening`, `relay`, `sharing`, `account`,
    /// `about` or `diagnostics`.
    pub pane: Option<String>,
    pub show: Option<bool>,
    /// `collapsed`, `expanded` or `full_window`.
    pub layout: Option<String>,
}

/// Whether this app can call Skip by voice from the panel.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipVoiceState {
    /// A call through Agent Relay Cloud (`voice_start`) can start. Always
    /// false with Skip on the person's own provider.
    pub available: bool,
    /// Why such a call is unavailable, in words for the person; none when it
    /// is available.
    pub reason: Option<String>,
    /// `local_turns` while the panel is on and a provider is ready: the
    /// core can answer spoken questions (`skip_panel.ask_stream` with
    /// `spoken` set, read with `ask_read`, stopped with `ask_cancel` when
    /// the person talks over it). It says only that the core is ready, on
    /// every platform: the app still needs speech recognition and speech of
    /// its own, and an app without them (GTK and Windows today) does not
    /// offer spoken turns. None from an older core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipVoiceStartParams {
    /// The app's WebRTC offer (SDP), at most 64 KiB.
    pub sdp: String,
    /// What the call starts knowing: the page's summary and its questions
    /// and answers, oldest first. The latest 20 are sent, each cut to 2,000
    /// characters.
    #[serde(default)]
    pub history: Vec<SkipTurn>,
}

/// A started call: Agent Relay Cloud's answer to the offer.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema, Serialize)]
pub struct SkipVoiceCall {
    /// The call's id, which its usage report names.
    pub session_id: String,
    /// The WebRTC answer (SDP).
    pub sdp: String,
    /// Seconds of calling left this month before this call.
    pub remaining_seconds: Option<f64>,
}

/// The call's final length, reported once the app has closed its WebRTC
/// connection: the report ends the call at Agent Relay Cloud.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipVoiceUsageParams {
    pub session_id: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema, Serialize)]
pub struct SkipVoiceUsage {
    /// False when the report is kept to send again (Cloud could not be
    /// reached, or asked to retry).
    pub reported: bool,
    pub remaining_seconds: Option<f64>,
}

/// One question asked with its answer read as it is written
/// (`skip_panel.ask_read`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipAskStream {
    pub id: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipAskReadParams {
    pub id: String,
    /// The `seq` last read; 0 at first. The read waits, up to ten seconds,
    /// for more of the answer than that.
    #[serde(default)]
    pub seen: u32,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipAskCancelParams {
    pub id: String,
}

/// The answer so far.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipAskProgress {
    /// Grows with each part of the answer; `text` changes only with it.
    pub seq: u32,
    /// Everything Skip has written so far.
    pub text: String,
    /// What Skip is looking up now, when it says.
    pub tool: Option<String>,
    /// The whole answer, once Skip is done; the question is then over.
    pub answer: Option<SkipAnswer>,
}

/// What Skip is asked to gather from the session index before a question
/// about work in a period: what got done, what is stuck, what overlaps.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipEvidenceParams {
    /// The period's start, in Unix milliseconds: sessions active since then.
    pub since_ms: i64,
    /// The period's end; none is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    /// The period as the person chose it, such as "Today" or "This week".
    pub period: String,
    /// Only these sessions (`source:session_id`), from a chosen task,
    /// person, agent or session; none is every session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    /// Sessions the person hid in this app (`source:session_id`): never read.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Handles given earlier in the same conversation, kept for the same
    /// sessions so earlier answers' links stay right.
    #[serde(default)]
    pub handles: Vec<SkipEvidenceReference>,
    /// Relay tasks the app already shows, with the sessions on each.
    #[serde(default)]
    pub tasks: Vec<SkipEvidenceTask>,
    /// Display titles the app shows for sessions (renamed ones included).
    #[serde(default)]
    pub titles: Vec<SkipEvidenceReference>,
}

/// A short handle such as `S3` that Skip cites for a session, and the
/// session it names.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipEvidenceReference {
    pub handle: String,
    /// `source:session_id`.
    pub key: String,
    pub title: String,
}

/// A task as the app shows it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipEvidenceTask {
    pub title: String,
    #[serde(default)]
    pub summary: String,
    /// State, such as `done`, `merged`, `failing` or `waiting`, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The sessions on it (`source:session_id`).
    #[serde(default)]
    pub keys: Vec<String>,
}

/// The evidence, as text for Skip's question and as a plain answer to show
/// when the local assistant cannot answer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SkipEvidence {
    /// The context sent with the question, at most 20,000 characters.
    pub text: String,
    /// Every handle the text uses.
    pub references: Vec<SkipEvidenceReference>,
    /// Sessions active in the period that match.
    pub matched: u32,
    /// Of those, the ones sent with an outcome excerpt.
    pub detailed: u32,
    /// Of those, the ones sent as one line each.
    pub listed: u32,
    /// Markdown listing the sessions with their outcomes, citing handles,
    /// straight from the index: shown when the local assistant fails.
    pub fallback: String,
    /// How long gathering took.
    pub build_ms: u64,
}
