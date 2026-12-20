//! Register the exact Codex chat at its first approved hosted MCP join.
//! The trusted PreToolUse hook proves the active thread and turn before
//! hosted MCP receives the call; it then syncs the native Desktop identity.
use crate::desktop_identity::Identities;
use agent_relay_node::relay::{
    outbound::{Outbound, OutboundError},
    peer,
    store::{is_uuid, SessionKind, Target},
};
use serde_json::{json, Value};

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
    let identities = Identities::new(outbound.core.clone());
    let _ = identities.refresh_worker_receipt(&target).await;
    identities.sync_desktop_identities().await;
    if !identities.codex_identity_accepted(&target) {
        // Roster credit can arrive after launch. It cannot supply the
        // immutable owner binding required by the scoped identity sync.
        let unbound = outbound.core.store.read(|store| {
            store
                .registration_for(&target)
                .and_then(|registration| registration.spawn.as_ref())
                .is_some_and(|spawn| spawn.owner.is_none())
        });
        if unbound {
            return Ok(deny(
                "Agent Relay cannot sync this spawned Codex chat because its owner was not verified at launch. Have the launching agent check the launch status, then retry after Desktop sync.",
            ));
        }
        return Ok(deny(
            "Agent Relay could not confirm this Codex chat was synced to your desktop account and workspace. Check Agent Relay Sessions and retry.",
        ));
    }
    Ok(json!({}))
}
