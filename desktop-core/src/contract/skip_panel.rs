//! The Skip panel: Skip summarizes the page the person is looking at and
//! answers questions about it (`crate::skip_panel`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether the panel is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipPanelState {
    pub enabled: bool,
    /// `AGENT_RELAY_SKIP_CHAT` decides, so the setting cannot change it.
    pub enabled_by_environment: bool,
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
    /// part of the open transcript. At most 10,000 characters are used.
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
