//! The control plane's session access failures, as the picker's stable codes
//! and sentences. Server text is never shown: it is not written for people.
//! The codes are `SessionAccessFailure` in the control plane's `openapi.yaml`
//! and the audience route's `not_in_team`, `unknown_team` and
//! `team_sync_off` (its docs/team-scoped-sessions.md).

use crate::contract::session_access_groups::{SessionAudience, SessionAudienceAnswer};
use agent_relay_node::relay::cloud_http::Answer;

/// How one failed answer is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// The card changed between the read and the write: read again and
    /// make the change once more.
    Retry,
    /// The write may have applied: read again and say so.
    Unknown,
    /// Stop with this code.
    Code(&'static str),
}

fn error_code(answer: &Answer) -> &str {
    answer.body["error"]
        .as_str()
        .or_else(|| answer.body["error"]["code"].as_str())
        .unwrap_or("")
}

fn conflict(code: &str) -> Failure {
    match code {
        "conflict" | "directory_stale" | "directory_expired" => Failure::Retry,
        // The workspace's team settings or groups moved since the read.
        _ => Failure::Code("changed"),
    }
}

fn not_found(code: &str) -> Failure {
    match code {
        "session_access_not_configured" => Failure::Code("not_configured"),
        "unknown_group" | "unknown_team" => Failure::Code("changed"),
        _ => Failure::Code("not_found"),
    }
}

fn refused(code: &str) -> Failure {
    match code {
        "handoff_not_exchanged" => Failure::Code("sign_in_required"),
        "not_in_team" => Failure::Code("refused"),
        // `not_access_admin`: neither the owner nor an access administrator.
        _ => Failure::Code("not_owner"),
    }
}

pub(super) fn classify(answer: &Answer) -> Failure {
    let code = error_code(answer);
    match answer.status {
        400 if code == "unknown_members" => Failure::Code("unknown_member"),
        400 => Failure::Code("refused"),
        401 => Failure::Code("sign_in_required"),
        403 => refused(code),
        404 => not_found(code),
        409 => conflict(code),
        504 => Failure::Unknown,
        _ => Failure::Code("unavailable"),
    }
}

pub(super) fn message(code: &str) -> &'static str {
    match code {
        "not_owner" => "Only the session's owner can change who can read it.",
        "changed" => {
            "Who can read this session changed while you were changing it. Check it and try again."
        }
        "unknown_member" => "No one in this workspace has that email.",
        "not_configured" => "This Agent Relay server doesn't manage who can read sessions.",
        "not_found" => "Agent Relay has no record of this session yet.",
        "outcome_unknown" => {
            "Agent Relay didn't confirm the change. It may have applied; check who can read this session."
        }
        "refused" => "Agent Relay refused this change.",
        "sign_in_required" => "Sign in again to change who can read this session.",
        "invalid_request" => "That change isn't available for this session.",
        _ => "Agent Relay couldn't be reached. Try again.",
    }
}

pub(super) fn reply(
    code: &'static str,
    audience: Option<SessionAudience>,
) -> SessionAudienceAnswer {
    SessionAudienceAnswer {
        ok: false,
        code: Some(code.into()),
        message: Some(message(code).into()),
        audience,
    }
}
