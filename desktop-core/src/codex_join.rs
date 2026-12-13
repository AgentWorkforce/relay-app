//! Register the exact Codex chat at its first approved hosted MCP join.
//! The trusted PreToolUse hook proves the active thread and turn before
//! hosted MCP receives the call; it then syncs the native Desktop identity.
use crate::desktop_identity::Identities;
use agent_relay_node::relay::{
    codex::stop_hook::{is_join_tool, QUESTION_EVENT},
    outbound::{Outbound, OutboundError},
    peer,
    store::{is_uuid, SessionKind, Target},
};
use serde_json::{json, Value};

pub(crate) fn matches(server: &str, fields: &Value) -> bool {
    fields["hook_event_name"] == QUESTION_EVENT
        && fields["tool_name"]
            .as_str()
            .is_some_and(|tool| is_join_tool(server, tool))
}

fn deny(reason: &str) -> Value {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
}

pub(crate) async fn route(
    outbound: &Outbound,
    pid: i32,
    uid: u32,
    fields: Value,
) -> Result<Value, OutboundError> {
    if uid != peer::current_uid() {
        return Err(OutboundError::not_a_session());
    }
    let Some(thread) = fields["session_id"].as_str().filter(|id| is_uuid(id)) else {
        return Ok(deny("Agent Relay could not verify this Codex chat."));
    };
    let Some(turn) = fields["turn_id"].as_str().filter(|id| !id.is_empty()) else {
        return Ok(deny("Agent Relay could not verify this Codex turn."));
    };
    let directory = outbound.core.plugins.sessions.clone();
    let thread = thread.to_ascii_lowercase();
    let turn = turn.to_owned();
    let checked = thread.clone();
    if !tokio::task::spawn_blocking(move || directory.codex_hook_turn_matches(pid, &checked, &turn))
        .await
        .unwrap_or(false)
    {
        return Ok(deny(
            "Agent Relay could not verify this Codex chat's active turn.",
        ));
    }
    let target = Target::new(SessionKind::Codex, thread);
    if outbound
        .core
        .register_target(&target, None, None)
        .await
        .is_err()
    {
        return Ok(deny(
            "Agent Relay could not register this Codex chat. Check Agent Relay Sessions and retry.",
        ));
    }
    if !Identities::new(outbound.core.clone())
        .sync_codex_join(&target)
        .await
    {
        return Ok(deny(
            "Agent Relay could not sync this Codex chat to its Desktop account and workspace. Check the sign-in for this MCP server and retry.",
        ));
    }
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_called_servers_profile_handles_a_join() {
        for (tool, expected) in [
            ("mcp__agent_relay__join_relay", [true, false]),
            ("mcp__agent_relay_alpha__join_relay", [false, true]),
            ("mcp__agent-relay-alpha__join_relay", [false, true]),
            ("mcp__agent_relay_sessions__join_relay", [false, false]),
        ] {
            let fields = json!({"hook_event_name": QUESTION_EVENT, "tool_name": tool});
            let actual =
                ["agent-relay", "agent-relay-alpha"].map(|server| matches(server, &fields));
            assert_eq!(actual, expected, "{tool}");
        }
    }
}
