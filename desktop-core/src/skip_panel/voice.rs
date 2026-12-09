//! Calling Skip by voice from the panel (`skip_panel.voice_*`).
//!
//! Skip answers with the person's own Claude Code or Codex, run here
//! headlessly, and neither takes a call: calling is unavailable, with the
//! reason, until this computer can speak with Skip itself. Nothing is sent
//! to Agent Relay Cloud, so no call starts there and none is charged.

use super::SkipPanel;
use crate::contract::skip_panel::*;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

/// Why calling is unavailable.
pub const UNAVAILABLE: &str = "Calling Skip isn't available yet: Skip answers with your own Claude Code or Codex, which can't take a call.";

impl SkipPanel {
    /// Whether the panel can call Skip here: not yet, and why.
    pub fn voice_state(&self) -> SkipVoiceState {
        SkipVoiceState {
            available: false,
            reason: Some(UNAVAILABLE.to_string()),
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
