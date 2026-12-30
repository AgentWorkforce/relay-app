//! The Agent Relay account and its session uploader.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The install an uploader command acts on: the site, and the account and
/// workspace signed in there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub site_url: String,
    pub account_id: Option<String>,
    pub workspace_id: Option<String>,
}

/// Which local sessions are uploaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[derive(clap::ValueEnum)]
#[schemars(extend("x-fallback" = "selected"))]
pub enum SharingMode {
    All,
    New,
    Selected,
}

impl SharingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SharingMode::All => "all",
            SharingMode::New => "new",
            SharingMode::Selected => "selected",
        }
    }
}

/// The upload state a person is shown: `not_running`, `paused`,
/// `needs_attention`, `conflict`, `offline`, `preparing`, `uploading` or
/// `up_to_date`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "offline"))]
pub enum Stage {
    NotRunning,
    Paused,
    NeedsAttention,
    Conflict,
    Offline,
    Preparing,
    Uploading,
    UpToDate,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct ConnectWorkspaceParams {
    /// The Agent Relay (Cloud) workspace, a UUID.
    pub workspace_id: String,
}

/// Pinned destination for the credential-only hosted MCP header helper.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct McpHeadersParams {
    pub site_url: String,
    pub workspace_id: String,
    pub account_id: String,
    #[serde(default)]
    pub provider: Option<String>,
}

/// Sensitive response available only through the same-user local core socket.
/// Never included in status, subscriptions, diagnostics or telemetry.
#[derive(Clone, Deserialize, JsonSchema, Serialize)]
pub struct McpHeaders {
    pub headers: std::collections::BTreeMap<String, String>,
}

/// Pinned destination and site profile for the release feed header helper.
/// The feed itself is Cloud's proposed contract, not a stable one.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct FeedHeadersParams {
    pub site_url: String,
    pub workspace_id: String,
    pub account_id: String,
    /// The build's site profile id: 1 to 32 lowercase ASCII letters or digits.
    pub profile_id: String,
}

/// Sensitive response available only through the same-user local core socket:
/// `Authorization`, `X-Agent-Relay-Profile` and `X-Agent-Relay-Desktop`.
/// Never included in status, subscriptions, diagnostics or telemetry.
#[derive(Clone, Deserialize, JsonSchema, Serialize)]
pub struct FeedHeaders {
    pub headers: std::collections::BTreeMap<String, String>,
}

/// `uploader.status`: the probe's status plus the stage the core derives.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct UploaderStatus {
    pub running: bool,
    pub paused: bool,
    pub sharing_mode: SharingMode,
    /// Saved upload membership/exclusion changes, independent of counts and
    /// delivery progress. Absent while upgrading or with an older probe.
    #[serde(default)]
    pub upload_policy_revision: Option<i64>,
    /// The install's directory, which holds `collector.log`.
    pub directory: Option<String>,
    /// A newer collector is replacing the running one.
    pub collector_replacing: bool,
    /// The running collector is an older build.
    pub collector_outdated: bool,
    pub delivery: UploadDelivery,
    pub sessions: SessionCounts,
    pub stage: Stage,
    /// The probe's sentence for the stage, when it has one.
    pub stage_message: Option<String>,
    /// The collector should be (re)started.
    pub needs_start: bool,
    /// The last cycle found the local journal full; `uploader.compact`
    /// frees it.
    pub journal_full: bool,
    /// The collector is upgrading local history.
    pub upgrading: bool,
    /// Records have waited `delivery::SUSTAINED_FAILURE_MS` with no
    /// acknowledgement, whatever the failure, while the collector runs
    /// unpaused and is not being replaced or upgrading. The stage is then
    /// `needs_attention`, except that a receiver conflict keeps `conflict`
    /// and a failed cycle with no delivery failure keeps `offline`.
    pub stalled: bool,
    /// The last Claude Code cloud-session listing. Absent before one has
    /// run or with an older probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_cloud: Option<ClaudeCloudHealth>,
    /// Upload settings the workspace's operator enforces, by name (for
    /// example `sharing_mode`: `all`). The apps lock an enforced setting.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub enforced_settings: std::collections::BTreeMap<String, String>,
    /// Uploads wait until the workspace operator's upload policy can be
    /// read: the read at the first sign-in to the workspace failed. The
    /// apps lock the upload policy and say why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uploads_withheld: bool,
    /// The sharing mode the workspace's organization suggests, while the
    /// install still shares under the app's own default: never enforced or
    /// locked, and absent while uploads are withheld or the policy was not
    /// read since sign-in. Nothing applies it; the person chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_sharing_mode: Option<SharingMode>,
    /// The Cloud workspace the attached install uploads to, which its
    /// uploaded sessions are in. Absent without an install or a workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// How sessions join the relay by themselves beside this Upload policy.
    /// Absent from a core where Upload policy always decided that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_connect: Option<AutoConnect>,
}

/// Auto-connect: whether sessions join the relay by themselves is the
/// `auto_activate` setting's alone, apart from what uploads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct AutoConnect {
    /// Only an install upgraded from a core where Upload policy decided
    /// which sessions join by themselves: that still holds, so nothing
    /// changed on upgrade, until the person first sets `auto_activate`.
    pub follows_upload_policy: bool,
}

/// Health of the Claude Code cloud-session source, credential-free.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaudeCloudHealth {
    pub state: ClaudeCloudHealthState,
    /// Plain-language cause and next step when not working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When this source was last checked, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    /// Its most recent successful listing, retained across later failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_success_ms: Option<i64>,
    /// The macOS OSStatus from a failed Keychain read, when one caused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keychain_error_code: Option<i32>,
    /// Claude Code's own sign-in would resume cloud sessions, and this
    /// computer can open it (`claude_cloud.sign_in`): Settings offers
    /// "Sign in to Claude Code".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub claude_code_sign_in: bool,
}

/// `claude_account.add`: the folder another Claude account signs in to.
/// Agent Relay watches it already, as a `.claude-<n>` beside the default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaudeAccountAdded {
    pub path: String,
}

/// `codex_account.add`: the home (`CODEX_HOME`) another Codex account signs
/// in to. Agent Relay watches it once it holds the login, as a `.codex-<n>`
/// beside the default, shared unless turned off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CodexAccountAdded {
    pub path: String,
}

/// `accounts.usage`: `refresh` asks for a new reading rather than the
/// cached one (kept five minutes; a refresh within 30 s of the last reading
/// gets that one).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountsUsageParams {
    #[serde(default)]
    pub refresh: bool,
}

/// `accounts.usage`: each Claude Code config folder's and Codex home's
/// subscription usage, Claude's first, each provider's default first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountsUsage {
    pub accounts: Vec<AccountUsage>,
}

/// One account's usage: its provider (`claude`, `codex`), its folder, and
/// its plan and limit windows when read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountUsage {
    pub provider: String,
    pub path: String,
    pub state: AccountUsageState,
    /// The plan (`pro`, `max`, `plus`…), when the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default)]
    pub windows: Vec<AccountUsageWindow>,
}

/// Whether an account's usage was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unavailable"))]
pub enum AccountUsageState {
    Read,
    /// No login in that folder, or it expired.
    SignedOut,
    /// macOS: the login is in the Keychain, which Agent Relay reads only
    /// while Claude cloud sessions are on and access was granted.
    NeedsKeychainAccess,
    /// The provider did not answer, or answered with nothing readable.
    Unavailable,
}

/// One limit window: `five_hour`, `weekly`, `weekly_<model>`, or
/// `<n>_minutes`; how much is used (0 to 100) and when it resets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountUsageWindow {
    pub window: String,
    pub used_percent: f64,
    /// Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_minutes: Option<u32>,
}

/// `provider_account.add`: the provider (`grok`, `copilot`, `pi`) to add
/// another account for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderAccountParams {
    pub provider: String,
}

/// `provider_account.add`: the folder the new account signs in to, and the
/// command that uses it (`GROK_HOME=… grok`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderAccountAdded {
    pub path: String,
    pub run: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "checking"))]
pub enum ClaudeCloudHealthState {
    Working,
    Checking,
    Blocked,
    NeedsAttention,
}

/// The upload job's delivery counters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct UploadDelivery {
    /// Every session's backlog has been read once.
    pub bootstrap_complete: bool,
    pub pending_records: u64,
    pub acknowledged_records: u64,
    pub skipped_records: u64,
    /// Receiver-proven conflicts retained for inspection and repair.
    pub quarantined_records: u64,
    pub unqueued_changes: u64,
    pub last_acknowledged_ms: Option<i64>,
    /// Why delivery is failing, as a sentence.
    pub failure: Option<String>,
    /// Why delivery is failing, as a code.
    pub failure_code: Option<DeliveryFailureCode>,
    /// While `failure_code` is `authentication_required`: why renewing the
    /// upload sign-in from Agent Relay's own failed.
    pub renewal_failure: Option<RenewalFailureCode>,
    /// A failure that is not retried on its own stopped uploads; they wait
    /// for `uploader.retry`, a sign-in or an update.
    #[serde(default)]
    pub stopped: bool,
    /// What the collector's last inspection of older ai-hist upload
    /// schedules found, when it was not clear: why `legacy_uploader_active`
    /// holds uploads, or why the inspection could not finish. Left out
    /// when empty, so an app reads its absence from an older core as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_schedule_jobs: Vec<LegacyScheduleJob>,
}

/// The allowlisted classes of a delivery failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryFailureCode {
    Transient,
    RateLimited,
    AuthenticationRequired,
    PermissionDenied,
    InvalidPayload,
    ReceiverRejected,
    UnsupportedEvidence,
    MappingVersionMismatch,
    DeliveryConflict,
    /// An older managed ai-hist uploader is scheduled on this computer.
    /// Retried: uploads resume by themselves once it is removed.
    LegacyUploaderActive,
}

/// What the last inspection of older ai-hist upload schedules found, as
/// fixed labels; never a path or scheduler output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LegacyScheduleJob {
    /// `~/Library/LaunchAgents/com.ai-hist.push.plist` exists.
    LaunchdPlist,
    /// launchd has `com.ai-hist.push` loaded.
    LaunchdLoaded,
    /// The crontab has the `# ai-hist push (managed)` line.
    ManagedCron,
    LaunchdPlistStatusUnknown,
    LaunchdStatusUnknown,
    CronStatusUnknown,
    HomeUnavailable,
    LegacyInstallerUnsupported,
}

impl LegacyScheduleJob {
    /// The fixed label.
    pub fn as_str(self) -> &'static str {
        match self {
            LegacyScheduleJob::LaunchdPlist => "launchd-plist",
            LegacyScheduleJob::LaunchdLoaded => "launchd-loaded",
            LegacyScheduleJob::ManagedCron => "managed-cron",
            LegacyScheduleJob::LaunchdPlistStatusUnknown => "launchd-plist-status-unknown",
            LegacyScheduleJob::LaunchdStatusUnknown => "launchd-status-unknown",
            LegacyScheduleJob::CronStatusUnknown => "cron-status-unknown",
            LegacyScheduleJob::HomeUnavailable => "home-unavailable",
            LegacyScheduleJob::LegacyInstallerUnsupported => "legacy-installer-unsupported",
        }
    }
}

/// Why the probe could not renew the upload sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RenewalFailureCode {
    /// No Agent Relay sign-in with time left.
    NoCloudSession,
    /// Cloud refused the person or workspace, or issued no usable session.
    CloudRefused,
    /// Cloud did not answer, was rate limiting or was failing.
    CloudUnreachable,
    /// Cloud issued a session for another destination.
    WrongDestination,
}

/// How many local sessions there are, and how many are shared.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct SessionCounts {
    pub total: u64,
    pub shared: u64,
    pub excluded: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UploaderStarted {
    pub running: bool,
    /// `false` when it was already running.
    pub started: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UploaderPaused {
    pub paused: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UploadsRetried {
    /// `false` when uploads were not stopped, so nothing changed.
    pub retried: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JournalCompacted {
    pub removed_records: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UploaderDisconnected {
    pub disconnected: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SharingParams {
    pub mode: SharingMode,
    /// The person was told that the switch re-sends the whole local history
    /// (`uploader.sharing.preview`'s `replays_history`) and agreed.
    /// `uploader.sharing.set` refuses such a switch without it; the preview
    /// ignores it.
    #[serde(default)]
    pub replay_confirmed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SharingChanged {
    pub sharing_mode: SharingMode,
    /// Whether the switch to `sharing_mode` re-sends the whole local
    /// history to Agent Relay Cloud: it starts a new delivery from the
    /// beginning, which can take hours while new sessions wait behind it.
    #[serde(default)]
    pub replays_history: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct PreviewParams {
    /// At most 100.
    pub limit: Option<usize>,
    /// Re-read local history rather than the probe's cache.
    #[serde(default)]
    pub refresh: bool,
}

/// `uploader.sessions.list`'s result.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct UploadSessions {
    pub sharing_mode: SharingMode,
    pub sessions: Vec<UploadSession>,
}

/// `uploader.sessions.preview`'s result, before any install exists.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct UploadPreview {
    pub sessions: Vec<UploadSession>,
}

/// One local session the uploader lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UploadSession {
    /// Locally observed profile artwork supplied by RelayHistory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<SessionAvatar>,
    pub source: String,
    pub session_id: String,
    /// The provider's profile/catalog title, else prompt, assistant text, or id.
    pub title: String,
    pub cwd: Option<String>,
    /// Stable local project identity. An empty value means the cwd is relay
    /// infrastructure; absence is kept for compatibility with older cores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub git_branch: Option<String>,
    pub first_activity_ms: Option<i64>,
    pub last_activity_ms: Option<i64>,
    /// Started by an agent rather than a person.
    pub is_agent: bool,
    /// The app a person chats with the session in, when it is not the
    /// provider's own: `conductor` or `paseo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The client that started the session, as the harness records it:
    /// Codex's `originator`, Claude's `entrypoint` (`claude-desktop` for a
    /// Claude app chat, `cli` for the terminal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub originator: Option<String>,
    /// Latest model observed in a bounded transcript read, otherwise catalog models.
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// Explicit reasoning effort reported by the harness; absent means unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub included: bool,
    pub status: UploadShareStatus,
    /// With `status` `waiting`: when the organization's oops window ends and
    /// the session uploads (Unix milliseconds), unless it is kept back first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload_hold_until_ms: Option<i64>,
}

/// Provider-native profile settings; desktop clients own rendering and motion.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAvatar {
    pub shape: Option<String>,
    pub color: Option<String>,
    pub image_data_url: Option<String>,
}

/// Where one session's upload stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unknown"))]
pub enum UploadShareStatus {
    NotShared,
    Uploading,
    Queued,
    /// Not yet proven uploaded or waiting.
    Checking,
    Uploaded,
    Shared,
    /// Held locally in the organization's oops window: it uploads once the
    /// session has been quiet for the whole window, unless it is kept back
    /// first. `upload_hold_until_ms` says when.
    Waiting,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SessionKeysParams {
    /// `source:session_id` keys.
    pub session_keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SessionsUpdated {
    pub updated: usize,
}

/// Exact typed consent is validated by the core, helper, and Cloud service.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ResetSessionsParams {
    pub confirmation: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct SessionsReset {
    pub reset: bool,
}

/// A bounded scan of matching catalog candidates in the requested global order.
/// Upload-state predicates are evaluated after bounded badge enrichment; an
/// empty page can still have a continuation. Cursors are revision-pinned.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct SessionQueryParams {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub presentation: Option<SessionQueryPresentation>,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub ascending: bool,
    pub cursor: Option<String>,
    pub known_revision: Option<u64>,
    pub limit: Option<usize>,
    #[serde(default)]
    pub hidden: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SessionQueryPage {
    /// Snapshot archive classification for only the rows returned on this page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_keys: Option<Vec<String>>,
    #[serde(default)]
    pub verification_pending: bool,
    #[serde(default)]
    pub unchanged: bool,
    pub sessions: Vec<UploadSession>,
    pub local_sessions: Vec<agent_relay_node::relay::contract::agents::LocalSession>,
    pub next_cursor: Option<String>,
    pub revision: u64,
    /// A request never inspects more than 200 candidates or returns over 256 KiB.
    pub candidates_scanned: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct SessionFacetParams {
    pub cursor: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionFacetsPage {
    pub harnesses: Vec<String>,
    pub projects: Vec<String>,
    pub next_cursor: Option<String>,
    pub revision: u64,
}

/// Small client presentation inputs shared by global order and row display.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionQueryPresentation {
    #[serde(default)]
    pub idle_names: Vec<String>,
    #[serde(default)]
    pub relay_states: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub upload_states: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub preparing: Vec<String>,
    /// What `sessions.activity` says each session is doing, by the row's
    /// key: the state of every session it reported, running or by history
    /// key. When present it alone decides a row's status for the status
    /// sort and `is:active`: a row with no entry has ended, and
    /// `idle_names` is not consulted. Absent, the status is judged from
    /// the session list as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_states:
        Option<std::collections::BTreeMap<String, crate::session_activity::SessionActivityState>>,
}

impl SessionQueryPresentation {
    /// The row's status from `activity_states`: `active` while a turn is
    /// under way or the session runs with no turn record, `idle` at its
    /// prompt, `finished` once ended or unreported. `None` when the client
    /// sent no states.
    pub fn activity_status(&self, key: &str) -> Option<&'static str> {
        use crate::session_activity::SessionActivityState::*;
        let states = self.activity_states.as_ref()?;
        Some(match states.get(key) {
            Some(Thinking | Tool | WaitingForYou | Running) => "active",
            Some(Idle | Unknown) => "idle",
            Some(Ended) | None => "finished",
        })
    }
}

impl SessionQueryParams {
    pub fn preparing(&self, key: &str) -> bool {
        self.presentation
            .as_ref()
            .is_some_and(|p| p.preparing.iter().any(|id| id == key))
    }

    /// Whether the row is active by the client's activity states; `None`
    /// when it sent none.
    pub fn active(&self, key: &str) -> Option<bool> {
        let status = self.presentation.as_ref()?.activity_status(key)?;
        Some(status == "active")
    }
}

/// How a sign-in gets its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    /// The browser through Cloud's login page, back to a loopback receiver.
    Browser,
    /// A device approval; a kept session is reused first.
    Device,
    /// A single-use enrollment key an administrator minted, read from
    /// `enrollment_key_file`; for headless installs that nobody approves.
    #[serde(rename = "enrollment_key")]
    EnrollmentKey,
}

/// `account.sign_in`'s parameters. The sign-in is to the site the core was
/// built for (`AGENT_RELAY_SITE_URL`); nothing in the request chooses it.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
pub struct SignInRequest {
    pub workspace: Option<String>,
    pub sharing: SharingMode,
    #[serde(default)]
    pub acknowledge_uninspected_schedules: bool,
    pub flow: Option<Flow>,
    /// The browser identity provider; absent preserves the default login
    /// flow. Read by a core built with an account (the desktop's browser
    /// sign-in); this core's own device sign-in ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<SignInProvider>,
    /// The absolute path of the file holding the enrollment key: required
    /// with the `enrollment_key` flow and refused with any other. The core
    /// reads the file itself, so the key never travels in a request, and
    /// deletes it once Cloud accepts the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrollment_key_file: Option<std::path::PathBuf>,
    /// The Claude Code on the web session this core runs in
    /// (`CLAUDE_CODE_REMOTE_SESSION_ID`, `cse_...`). A device sign-in names
    /// it, with `workspace`, when it starts, so that session may approve its
    /// own code (`approve_relay_device`); the report's `web_session` (the
    /// bound session's hash) says whether Cloud took it, and which session. One that is not well formed is left out.
    /// Other flows ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_session_id: Option<String>,
}

/// `account.login_config`'s result: what a self-host site's sign-in page
/// offers, for the sign-in screen to show. `available` is false when the
/// build is for the production site or its site published none; the screen
/// is then shown as it always was. The password, when allowed, is typed on
/// the site's page in the browser, never in the Desktop.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginConfig {
    pub available: bool,
    /// The site's logo: an absolute https URL with no credentials.
    pub logo_url: Option<String>,
    /// The organisation's name, shown under the lockup, beside any logo.
    pub org_name: Option<String>,
    /// The single sign-on provider's display name, when the site allows it.
    pub oidc_name: Option<String>,
    /// The Microsoft sign-in's display name, when the site has it configured.
    pub microsoft_name: Option<String>,
    pub email_link: bool,
    pub password: bool,
    /// The allowed methods in one line, worded the same on every platform.
    pub methods_line: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SignInProvider {
    Google,
    Microsoft,
}

impl Flow {
    /// Desktop sign-in uses the browser and a PKCE loopback handoff on both platforms.
    /// Remote/headless callers can explicitly request the device flow.
    pub fn platform() -> Flow {
        Flow::Browser
    }
}
