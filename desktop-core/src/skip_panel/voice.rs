//! Calling Skip by voice from the panel (`skip_panel.voice_*`).
//!
//! The app makes a WebRTC offer and the core takes it to Agent Relay Cloud's
//! GPT-Live broker (`voice/live-sessions`) as the signed-in person, with the
//! page's conversation as what the call starts knowing. The app holds no
//! provider key. Once the app has closed the call's WebRTC connection it
//! reports the call's length (`voice_usage`); that report ends the call at
//! Cloud. A report is kept until Cloud takes it: Cloud keeps the largest
//! length reported for a call, so sending the same report again after a
//! lost answer never charges twice. A report is only ever sent for the
//! site and workspace the call was started in.
//!
//! Only the Mac app has a WebRTC stack; elsewhere the core reports calling
//! as unavailable, with the reason, and starts nothing.

use super::SkipPanel;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// `<app data>/skip-voice-calls.json`: calls started here whose length Cloud
/// has not taken yet.
pub const CALLS_FILE: &str = "skip-voice-calls.json";
/// Cloud's limits on what a call starts knowing.
pub const HISTORY: usize = 20;
pub const HISTORY_CHARS: usize = 2_000;
pub const SDP_BYTES: usize = 64 * 1024;
/// Cloud ends a call after 30 minutes.
pub const LONGEST_CALL_SECONDS: f64 = 30.0 * 60.0;
/// A report Cloud never takes is dropped after a week.
const KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const AGENT: &str = "skip";

/// Why this build cannot call, when it cannot.
pub fn platform_reason() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        None
    } else if cfg!(windows) {
        Some("Calling Skip isn't available on Windows yet: this app has no voice connection (WebRTC) here.")
    } else {
        Some("Calling Skip isn't available on Linux yet: this app has no voice connection (WebRTC) here.")
    }
}

/// One call started here, until Cloud takes its length.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub session_id: String,
    pub site_url: String,
    pub workspace_id: String,
    pub started_ms: i64,
    /// The length the app reported; none while the call may still run.
    pub seconds: Option<f64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Calls {
    calls: Vec<Call>,
}

/// What became of one report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Taken,
    /// Send it again later: Cloud was not reached, asked for a retry, or
    /// the sign-in needs renewing.
    Again,
    /// Cloud refused it for good (an unknown call, someone else's, a bad
    /// report): sending it again cannot help.
    Dropped,
}

/// How Cloud's answer to a report is taken.
pub fn outcome(result: &Result<Value, CloudError>) -> Outcome {
    match result {
        Ok(_) => Outcome::Taken,
        Err(CloudError::Unreachable | CloudError::SignedOut | CloudError::Rejected) => {
            Outcome::Again
        }
        Err(CloudError::Status { status, .. })
            if *status == 408 || *status == 429 || *status >= 500 =>
        {
            Outcome::Again
        }
        Err(_) => Outcome::Dropped,
    }
}

/// The history a call starts with: the page's summary (the first turn,
/// Skip's) and the latest turns after it, `HISTORY` in all as Cloud takes,
/// each cut to `HISTORY_CHARS`.
pub fn history(turns: &[SkipTurn]) -> Vec<Value> {
    let kept: Vec<(usize, Value)> = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| turn.role == "user" || turn.role == "assistant")
        .filter_map(|(index, turn)| {
            let text: String = turn.content.trim().chars().take(HISTORY_CHARS).collect();
            (!text.trim().is_empty())
                .then(|| (index, json!({"role": turn.role, "text": text.trim_end()})))
        })
        .collect();
    // The summary is kept only when it is the first turn and was kept
    // itself: an empty one leaves nothing in its place.
    let summary = matches!(kept.first(), Some((0, turn)) if turn["role"] == "assistant") as usize;
    let kept: Vec<Value> = kept.into_iter().map(|(_, turn)| turn).collect();
    if kept.len() <= HISTORY {
        return kept;
    }
    let mut sent = kept[..summary].to_vec();
    sent.extend_from_slice(&kept[kept.len() - (HISTORY - summary)..]);
    sent
}

/// Cloud's own words when it said why, else `fallback`.
fn cloud_words(error: &CloudError, fallback: &str) -> String {
    match error {
        CloudError::Status {
            message: Some(message),
            ..
        } => message.clone(),
        _ => fallback.to_string(),
    }
}

fn start_error(error: CloudError) -> RpcError {
    match error {
        CloudError::SignedOut | CloudError::Rejected => {
            RpcError::new(ErrorKind::NotSignedIn, error.to_string())
        }
        CloudError::Status { status: 429, .. } => RpcError::new(
            ErrorKind::Busy,
            cloud_words(&error, "Too many calls are already running."),
        ),
        CloudError::Status { status: 503, .. } => RpcError::new(
            ErrorKind::CloudFailed,
            cloud_words(&error, "Calling Skip isn't available right now."),
        ),
        other => RpcError::cloud(&other),
    }
}

/// The calls file, read and rewritten under one lock per process.
pub struct CallLog {
    path: PathBuf,
}

static LOCK: Mutex<()> = Mutex::new(());

impl CallLog {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            path: app_data_dir.join(CALLS_FILE),
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Calls>(&bytes).ok())
            .map(|saved| saved.calls)
            .unwrap_or_default()
    }

    /// Changes the saved calls with `change`, returning what it returns.
    fn update<T>(&self, change: impl FnOnce(&mut Vec<Call>) -> T) -> Result<T, RpcError> {
        let _held = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut calls = self.calls();
        let answer = change(&mut calls);
        let bytes = serde_json::to_vec(&Calls { calls })
            .map_err(|_| RpcError::new(ErrorKind::StoreFailed, "The call could not be saved."))?;
        super::write_atomic(&self.path, &bytes)
            .map_err(|_| RpcError::new(ErrorKind::StoreFailed, "The call could not be saved."))?;
        Ok(answer)
    }

    pub fn started(&self, call: Call) -> Result<(), RpcError> {
        self.update(|calls| {
            calls.retain(|c| c.session_id != call.session_id);
            calls.push(call);
        })
    }

    /// Notes the length the app reported, keeping the largest; false when
    /// no call here has `session_id`.
    pub fn ended(&self, session_id: &str, seconds: f64) -> Result<bool, RpcError> {
        self.update(|calls| {
            let Some(call) = calls.iter_mut().find(|c| c.session_id == session_id) else {
                return false;
            };
            call.seconds = Some(call.seconds.map_or(seconds, |s| s.max(seconds)));
            true
        })
    }

    /// Calls the app left running when it stopped (it runs one call at a
    /// time, so any still open when a new one starts are over): each is
    /// given its whole age, at most a call's longest, for Cloud to clamp.
    pub fn end_left_open(&self, now_ms: i64) -> Result<(), RpcError> {
        self.update(|calls| {
            for call in calls.iter_mut().filter(|c| c.seconds.is_none()) {
                let age = (now_ms - call.started_ms).max(0) as f64 / 1000.0;
                call.seconds = Some(age.min(LONGEST_CALL_SECONDS));
            }
        })
    }

    fn settle(&self, session_id: &str, outcome: Outcome, now_ms: i64) -> Result<(), RpcError> {
        self.update(|calls| {
            calls.retain(|c| {
                let gone = c.session_id == session_id && outcome != Outcome::Again;
                !gone && now_ms - c.started_ms < KEEP_MS
            });
        })
    }
}

/// Sends every finished call's length that belongs to `site`/`workspace`
/// and Cloud has not taken; reports for another sign-in wait for it. The
/// outcome for `wanted`, when it was sent, and the minutes left Cloud gave.
async fn report(
    core: &Arc<Core>,
    log: &CallLog,
    site: &str,
    workspace: &str,
    wanted: Option<&str>,
    now_ms: i64,
) -> Result<(Option<Outcome>, Option<f64>), RpcError> {
    let mut wanted_outcome = None;
    let mut remaining = None;
    let due: Vec<Call> = log
        .calls()
        .into_iter()
        .filter(|c| c.seconds.is_some() && c.site_url == site && c.workspace_id == workspace)
        .collect();
    for call in due {
        let path = format!(
            "/workspaces/{}/voice/live-sessions/{}/usage",
            segment(workspace),
            segment(&call.session_id)
        );
        let body = json!({"seconds": call.seconds.unwrap_or_default()});
        let result = core.plugins.cloud.request("POST", path, Some(body)).await;
        let outcome = outcome(&result);
        if let Ok(answer) = &result {
            remaining = answer["remainingSeconds"].as_f64().or(remaining);
        }
        log.settle(&call.session_id, outcome, now_ms)?;
        if wanted == Some(call.session_id.as_str()) {
            wanted_outcome = Some(outcome);
        }
    }
    Ok((wanted_outcome, remaining))
}

/// Ends a call whose start could not be saved: its length (none) is sent
/// once, since nothing here would send it again.
async fn end_unsaved(core: &Arc<Core>, workspace: &str, session_id: &str) {
    let path = format!(
        "/workspaces/{}/voice/live-sessions/{}/usage",
        segment(workspace),
        segment(session_id)
    );
    let _ = core
        .plugins
        .cloud
        .request("POST", path, Some(json!({"seconds": 0})))
        .await;
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn account(core: &Arc<Core>) -> Result<(String, String), RpcError> {
    let account = core.plugins.cloud.account().ok_or_else(|| {
        RpcError::new(
            ErrorKind::NotSignedIn,
            "Sign in to Agent Relay to call Skip.",
        )
    })?;
    if account.workspace_id.is_empty() {
        return Err(RpcError::new(
            ErrorKind::NotSignedIn,
            "Connect to an Agent Relay workspace to call Skip.",
        ));
    }
    Ok((account.site_url, account.workspace_id))
}

impl SkipPanel {
    /// Whether the panel can call Skip here, and why not.
    pub fn voice_state(&self) -> SkipVoiceState {
        let reason = platform_reason().map(str::to_string).or_else(|| {
            (!self.is_enabled()).then(|| "Turn on the Skip panel to call Skip.".to_string())
        });
        SkipVoiceState {
            available: reason.is_none(),
            reason,
        }
    }

    /// `voice_state`, after sending any lengths Cloud has not taken yet:
    /// the app reads it every 30 seconds, so a report kept after a failure
    /// is not left waiting for the next call.
    pub(crate) async fn voice_state_now(&self, core: &Arc<Core>) -> SkipVoiceState {
        let log = self.calls();
        let pending = log.calls().iter().any(|call| call.seconds.is_some());
        if let (true, Ok((site, workspace))) = (pending, account(core)) {
            let _ = report(core, &log, &site, &workspace, None, now_ms()).await;
        }
        self.voice_state()
    }

    fn voice_allowed(&self) -> Result<(), RpcError> {
        match self.voice_state().reason {
            Some(reason) => Err(RpcError::new(ErrorKind::Refused, reason)),
            None => Ok(()),
        }
    }

    pub fn calls(&self) -> CallLog {
        CallLog::new(&self.app_data_dir)
    }

    /// Starts a call with Skip from the app's offer.
    pub(crate) async fn voice_start(
        &self,
        core: &Arc<Core>,
        params: &SkipVoiceStartParams,
    ) -> Result<SkipVoiceCall, RpcError> {
        self.voice_allowed()?;
        let (site, workspace) = account(core)?;
        let sdp = params.sdp.trim();
        if sdp.is_empty() || params.sdp.len() > SDP_BYTES {
            return Err(RpcError::invalid_params(
                "The call's offer is missing or too large.",
            ));
        }
        let log = self.calls();
        log.end_left_open(now_ms())?;
        // Earlier calls' lengths go first, so a call left open stops
        // holding one of the person's call slots.
        report(core, &log, &site, &workspace, None, now_ms()).await?;
        let body = json!({"sdp": params.sdp, "agent": AGENT, "history": history(&params.history)});
        let path = format!("/workspaces/{}/voice/live-sessions", segment(&workspace));
        let answer = core
            .plugins
            .cloud
            .request("POST", path, Some(body))
            .await
            .map_err(start_error)?;
        let unreadable = || {
            RpcError::new(
                ErrorKind::CloudFailed,
                "Agent Relay Cloud returned an unreadable answer to the call. Try again.",
            )
        };
        let session_id = answer["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(unreadable)?;
        // From here Cloud holds one of the person's call slots for this
        // call: any failure ends it at once rather than leaving it to run.
        let call = Call {
            session_id: session_id.to_string(),
            site_url: site.clone(),
            workspace_id: workspace.clone(),
            started_ms: now_ms(),
            seconds: None,
        };
        if let Err(error) = log.started(call) {
            end_unsaved(core, &workspace, session_id).await;
            return Err(error);
        }
        let Some(answer_sdp) = answer["sdp"].as_str().filter(|sdp| !sdp.is_empty()) else {
            log.ended(session_id, 0.0)?;
            report(core, &log, &site, &workspace, Some(session_id), now_ms()).await?;
            return Err(unreadable());
        };
        Ok(SkipVoiceCall {
            session_id: session_id.to_string(),
            sdp: answer_sdp.to_string(),
            remaining_seconds: answer["remainingSeconds"].as_f64(),
        })
    }

    /// Reports a call's length once the app has closed its connection. The
    /// report is kept and sent again when Cloud does not take it now; it is
    /// only sent for the site and workspace the call started in.
    pub(crate) async fn voice_usage(
        &self,
        core: &Arc<Core>,
        params: &SkipVoiceUsageParams,
    ) -> Result<SkipVoiceUsage, RpcError> {
        if !params.seconds.is_finite() || params.seconds < 0.0 {
            return Err(RpcError::invalid_params(
                "A call's length is a non-negative number of seconds.",
            ));
        }
        let log = self.calls();
        let Some(call) = log
            .calls()
            .into_iter()
            .find(|c| c.session_id == params.session_id)
        else {
            return Err(RpcError::invalid_params(
                "No call with that id was started here.",
            ));
        };
        log.ended(&call.session_id, params.seconds)?;
        let (site, workspace) = match account(core) {
            Ok(account) => account,
            Err(_) => {
                return Ok(SkipVoiceUsage {
                    reported: false,
                    remaining_seconds: None,
                })
            }
        };
        let (outcome, remaining) = report(
            core,
            &log,
            &site,
            &workspace,
            Some(&call.session_id),
            now_ms(),
        )
        .await?;
        Ok(SkipVoiceUsage {
            reported: outcome.is_some_and(|o| o != Outcome::Again),
            remaining_seconds: remaining,
        })
    }
}

#[cfg(test)]
mod tests;
