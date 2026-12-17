//! Copilot's local exact-call intents and dispatch-time hosted MCP transport.
//! A pending intent is not a Cloud proof or a replacement for native ownership.
mod control;
pub(crate) mod forward;
pub mod observer;
pub(crate) mod stdio;

pub(crate) const ROUTE: &str = "/copilot/mcp";

// Live host seals and exact native chat proofs are checked repeatedly before
// dispatch. A measured desktop call needed 47 seconds for those checks alone;
// retain one absolute bound with room for verification and the hosted reply.
pub(super) const DISPATCH_BUDGET: std::time::Duration = std::time::Duration::from_secs(120);
pub(super) const LOCAL_RESPONSE_BUDGET: std::time::Duration = std::time::Duration::from_secs(140);
const _: () = assert!(LOCAL_RESPONSE_BUDGET.as_millis() > DISPATCH_BUDGET.as_millis());

/// Runs only when Copilot launches this app-owned MCP helper normally.
pub fn main(args: &[String]) -> i32 {
    stdio::run(args)
}
pub(crate) mod intent;
pub(crate) mod peer;

pub(crate) use intent::Registry;

pub(crate) fn issue(
    account: &crate::account::Account,
    pid: i32,
    uid: u32,
    sid: &str,
    tool: &str,
    args: serde_json::Value,
    owner: intent::Owner,
) -> Result<serde_json::Value, agent_relay_node::relay::outbound::OutboundError> {
    use serde_json::json;
    let installer = account.mcp_config.get().ok_or_else(unavailable)?;
    let peer = account
        .copilot_dispatch
        .verifier
        .hook(installer, pid, uid, sid)
        .map_err(|_| unavailable())?;
    let journal = control::anchor(&peer::journal(installer, sid)).map_err(|_| unavailable())?;
    let call = intent::Call {
        sid: sid.into(),
        tool: tool.into(),
        args,
        owner,
        peer,
        journal,
        authority: installer.copilot_epoch(),
    };
    account
        .copilot_dispatch
        .retire_invalid(&call, |ticket, pending| {
            control::inspect(
                &peer::journal(installer, &pending.sid),
                pending,
                ticket,
                chrono::Utc::now().timestamp_millis(),
            )
            .is_err()
        });
    let (ticket, call) = account
        .copilot_dispatch
        .issue(call, std::time::Instant::now())
        .map_err(|_| unavailable())?;
    let mut args = call.args;
    args[crate::claude_attestation::FIELD] = serde_json::json!(ticket);
    Ok(json!({"modifiedArgs":args}))
}

/// Names the repair for the common case, a chat that is not on the relay yet:
/// its join is refused too, because the chat has no registration to prove.
const UNAVAILABLE: &str = "Agent Relay could not verify this Copilot call. If this chat is not on the relay yet, ask the person to put it on the relay in Agent Relay, then call join_relay again. Otherwise reconnect the managed MCP server. Do not repeat an ambiguous send.";

fn unavailable() -> agent_relay_node::relay::outbound::OutboundError {
    agent_relay_node::relay::outbound::OutboundError::new(
        409,
        "copilot_dispatch_unavailable",
        UNAVAILABLE,
    )
}

/// Every refusal class this code or the public validator produces. A closed
/// list: the class reaches logs and `error.data.class`, so nothing outside it
/// may pass, whatever its shape.
pub(crate) const REFUSAL_CLASSES: &[&str] = &[
    // Route.
    "authority_changed",
    "owner_changed",
    "native_peer_changed",
    "caller_unverified",
    "request_invalid",
    "ticket_missing",
    "intent_mismatch",
    "binding_mismatch",
    "account_changed",
    "provider_unconfigured",
    "provider_changed",
    "deadline_expired",
    "approval_pending",
    "attestation_key_unavailable",
    "attestation_failed",
    "outcome_unknown",
    // Core and stdio.
    "core_refused",
    "core_unreachable",
    "refused",
    "copilot_dispatch_unavailable",
    // Peer verification.
    "native_platform_unavailable",
    "native_peer_unavailable",
    "native_helper_outdated",
    "native_chat_unavailable",
    // Approval journal.
    "native_control_unavailable",
    "native_control_replaced",
    "native_control_incomplete",
    "native_control_overflow",
    "native_control_invalid",
    "native_call_unavailable",
    "native_call_mismatch",
    "native_call_cancelled",
    "native_call_ambiguous",
    "native_call_already_completed",
    "native_permission_mismatch",
    "native_permission_unavailable",
    "native_permission_denied",
    "native_permission_expired",
    // Intent registry.
    "invalid_call",
    "intent_capacity",
    "intent_unavailable",
    "dispatch_capacity",
    "unknown_or_expired_intent",
    "intent_changed_or_expired",
    "already_dispatched_result_unavailable",
    "dispatch_in_doubt_do_not_repeat",
    "intent_rejected",
    // Cursor's attested transport (`cursor_dispatch`).
    "cursor_attestation_unavailable",
    "cursor_chat_unknown",
    "cursor_hook_unverified",
    "cursor_intent_missing",
    "cursor_intent_ambiguous",
    "cursor_intent_capacity",
    "cursor_args_too_large",
    "cursor_call_invalid",
];

/// A diagnostic refusal class: a member of [`REFUSAL_CLASSES`]. Anything else
/// is reported as `refused`, so no ticket, token, session, argument, path,
/// account value or unknown Core code can pass.
pub(crate) fn refusal_class(reason: &str) -> &str {
    if REFUSAL_CLASSES.contains(&reason) {
        reason
    } else {
        "refused"
    }
}

/// Records why Core refused a native call: the class only, never call data.
fn log_refusal(class: &str) {
    eprintln!(
        "[copilot-dispatch] refused a native call: {}",
        refusal_class(class)
    );
}

/// The route's refusal. The stdio helper reads the class from the error code.
fn refused(reason: &'static str) -> agent_relay_node::relay::outbound::OutboundError {
    log_refusal(reason);
    agent_relay_node::relay::outbound::OutboundError::new(409, refusal_class(reason), UNAVAILABLE)
}

/// Adds the refusal class to a JSON-RPC error without changing its message.
pub(crate) fn classified(mut reply: serde_json::Value, class: &str) -> serde_json::Value {
    if reply["error"].is_object() {
        reply["error"]["data"] = serde_json::json!({ "class": refusal_class(class) });
    }
    reply
}

/// How each client restarts its Agent Relay MCP server, for
/// [`helper_outdated`].
pub(crate) const COPILOT_RESTART: &str = "in VS Code: MCP: List Servers → Agent Relay → Restart; in the GitHub Copilot app: restart the app";
pub(crate) const CURSOR_RESTART: &str =
    "in Cursor: Cursor Settings → Tools & MCP → turn Agent Relay off and on again";
pub(crate) const ANTIGRAVITY_RESTART: &str =
    "in Antigravity: the agent panel's … menu → MCP Servers → Manage MCP Servers → Refresh";

/// The reply to a helper refused as [`peer::HELPER_OUTDATED`]: one still
/// running from before an update. Core answers with it as a successful
/// route reply, so every helper version passes it to the chat unchanged.
/// It names no `data.class`: an older Cursor helper would replace a
/// classified message with its generic text.
pub(crate) fn helper_outdated(id: &serde_json::Value, restart: &str) -> serde_json::Value {
    let message = format!(
        "This chat's Agent Relay MCP server is not the one this version of Agent Relay \
         installed, most likely one left running from before an update. Nothing was sent. \
         Restart the Agent Relay MCP server ({restart}), then retry. If this keeps happening, \
         use Fix in Agent Relay."
    );
    serde_json::json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}})
}

mod route;
pub(crate) use route::{binding_current, protocol, route};

#[cfg(test)]
mod refusal_class_tests {
    use super::*;

    #[test]
    fn refusal_class_is_a_closed_allowlist() {
        for class in REFUSAL_CLASSES {
            assert_eq!(refusal_class(class), *class);
        }
        for reason in [
            "session_abc123",
            &"0123456789abcdef".repeat(4),
            "ticket tk_secret /Users/me",
            "",
            "Authority_Changed",
        ] {
            assert_eq!(refusal_class(reason), "refused", "{reason}");
        }
    }

    #[test]
    fn route_classes_are_all_listed() {
        for class in [
            "authority_changed",
            "owner_changed",
            "native_peer_changed",
            "caller_unverified",
            "request_invalid",
            "ticket_missing",
            "intent_mismatch",
            "binding_mismatch",
            "account_changed",
            "provider_unconfigured",
            "provider_changed",
            "deadline_expired",
            "approval_pending",
            "attestation_key_unavailable",
            "attestation_failed",
            "outcome_unknown",
        ] {
            assert!(REFUSAL_CLASSES.contains(&class), "{class}");
        }
    }
}
