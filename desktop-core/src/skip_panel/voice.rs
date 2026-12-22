//! Calling Skip by voice from the panel (`skip_panel.voice_*`).
//!
//! Skip answers with the person's own Claude Code or Codex, run here
//! headlessly, and neither takes a call: a call through Agent Relay Cloud
//! is unavailable, with the reason, and an older app that only knows that
//! call keeps calling hidden. Nothing is sent to Agent Relay Cloud, so no
//! call starts there and none is charged.
//!
//! `mode` is [`LOCAL_TURNS`] while the panel is on and a provider is
//! ready: the core can answer spoken questions, each an ordinary
//! `ask_stream` with `spoken` set, owned by the app's connection and
//! stopped with `ask_cancel`. It says only that the core is ready, on every
//! platform. Listening and speaking are the app's own: an app without
//! speech recognition and speech (GTK and Windows today) does not offer
//! spoken turns.

use super::SkipPanel;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

/// `mode` while the core can answer spoken turns.
pub const LOCAL_TURNS: &str = "local_turns";

/// Why calling is unavailable.
pub const UNAVAILABLE: &str = "Calling the Orchestrator isn't available yet: it answers with your own Claude Code or Codex, which can't take a call.";

impl SkipPanel {
    /// Whether the panel can call Skip here: never through Cloud, and why;
    /// in spoken turns while the panel is on and a provider is ready.
    pub async fn voice_state(&self) -> SkipVoiceState {
        let ready = self.is_enabled() && self.provider().await.is_ok();
        SkipVoiceState {
            available: false,
            reason: Some(UNAVAILABLE.to_string()),
            mode: ready.then(|| LOCAL_TURNS.to_string()),
        }
    }

    /// Refuses: no call can start.
    pub(crate) fn voice_start(
        &self,
        _params: &SkipVoiceStartParams,
    ) -> Result<SkipVoiceCall, RpcError> {
        Err(RpcError::new(ErrorKind::Refused, UNAVAILABLE))
    }

    /// Refuses: no call was started here to report.
    pub(crate) fn voice_usage(
        &self,
        _params: &SkipVoiceUsageParams,
    ) -> Result<SkipVoiceUsage, RpcError> {
        Err(RpcError::invalid_params(
            "No call with that id was started here.",
        ))
    }
}

#[cfg(test)]
mod tests;
