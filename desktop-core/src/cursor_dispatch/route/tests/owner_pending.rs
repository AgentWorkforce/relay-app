//! A new Cursor chat's first identity call after a core restart, in the
//! window where the Cloud account binding is back but Desktop has not yet
//! re-attached the signed-in owner (`agent_owner` is unset until then). The
//! call is refused as `cursor_owner_pending`, for a retry: nothing is
//! registered and no ownerless agent is created. Once the owner is attached
//! the next call registers the chat for that owner.
use super::fresh_chat::{admit, cursor_registrations, fresh, signed_in, FRESH};
use super::routes::{holding, HOOK_PID};
use super::*;
use agent_relay_node::relay::cloud_session::AgentOwner;

fn detach_owner(f: &Fixture) {
    *f.cloud.owner.lock().unwrap() = None;
}

fn attach_owner(f: &Fixture, owner: AgentOwner) {
    *f.cloud.owner.lock().unwrap() = Some(owner);
}

/// Nothing was put on the relay for `FRESH`, here or on Relaycast, and no
/// agent names an owner.
fn nothing_registered(f: &Fixture, relaycast: &super::fresh_chat::Relaycast) {
    assert!(cursor_registrations(f).is_empty());
    assert!(super::super::registered(&f.core, FRESH).is_none());
    assert_eq!(relaycast.registrations(), 0);
    assert!(f.core.store.read(|store| store.agent_owners.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_call_before_the_owner_is_attached_is_told_to_retry() {
    let (f, relaycast) = fresh(true).await;
    detach_owner(&f);
    // The binding is present: only the owner is missing.
    assert!(f.core.store.read(|store| store
        .cloud
        .as_ref()
        .is_some_and(|cloud| cloud.account_workspace_id.as_deref() == Some(WORKSPACE))));
    assert_eq!(
        accepted(&account(&f), &f.core, HOOK_PID, FRESH, &holding(&f, FRESH)),
        Ok(Chat::Unregistered)
    );
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_owner_pending")
    );
    nothing_registered(&f, &relaycast);
    assert_eq!(account(&f).copilot_dispatch.cursor_intents.len(), 0);

    // The helper's call that follows carries no proof and is not forwarded.
    let (reply, posted) = run(
        dispatch(&f, "send_relay_message", json!({"to":"peer","text":"x"})),
        &helper_table(&f),
    );
    assert_eq!(class(&reply), "cursor_intent_missing");
    assert!(posted.is_none());
    nothing_registered(&f, &relaycast);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_not_yet_verified_for_the_bound_workspace_is_pending_too() {
    // An attached owner of another workspace, one with no user id, and a
    // binding that names no account workspace yet.
    let (f, relaycast) = fresh(true).await;
    for owner in [
        AgentOwner {
            user_id: "user-1".into(),
            workspace_id: Some("other-workspace".into()),
        },
        AgentOwner {
            user_id: "user-1".into(),
            workspace_id: None,
        },
        AgentOwner {
            user_id: String::new(),
            workspace_id: Some(WORKSPACE.into()),
        },
    ] {
        attach_owner(&f, owner.clone());
        assert_eq!(
            admit(&f, HOOK_PID, holding(&f, FRESH)).await,
            Err("cursor_owner_pending"),
            "{owner:?}"
        );
    }
    attach_owner(&f, signed_in());
    f.core
        .store
        .update(|store| store.cloud.as_mut().unwrap().account_workspace_id = None)
        .unwrap();
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_owner_pending")
    );
    nothing_registered(&f, &relaycast);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_owner_is_attached_the_next_call_registers_the_chat_for_them() {
    let (f, relaycast) = fresh(true).await;
    detach_owner(&f);
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_owner_pending")
    );
    nothing_registered(&f, &relaycast);

    attach_owner(&f, signed_in());
    assert_eq!(admit(&f, HOOK_PID, holding(&f, FRESH)).await, Ok(()));
    let registered = cursor_registrations(&f);
    assert_eq!(registered.len(), 1);
    assert_eq!(relaycast.registrations(), 1);
    assert_eq!(
        f.core
            .store
            .read(|store| store.agent_owners.get(&registered[0].agent_id).cloned()),
        Some(signed_in())
    );

    // The announcement is kept and the helper signs the call as the chat.
    let arguments = json!({"to":"synthetic-peer","text":"synthetic-message"});
    let input = json!({
        "conversation_id": FRESH, "tool_use_id": TUID,
        "tool_name": "send_relay_message", "tool_input": arguments.to_string(),
    });
    let generation = f.cloud.generation.load(std::sync::atomic::Ordering::SeqCst);
    let now = Instant::now();
    keep(
        &account(&f).copilot_dispatch.cursor_intents,
        announced(&input, generation).unwrap(),
        now,
        now,
    )
    .unwrap();
    let (reply, posted) = run(
        dispatch(&f, "send_relay_message", arguments),
        &helper_table(&f),
    );
    assert!(reply.get("error").is_none(), "{reply}");
    let proof = posted.unwrap().1["params"]["arguments"][FIELD]
        .as_str()
        .unwrap()
        .to_owned();
    let encoded = proof.split('.').nth(1).unwrap();
    let payload: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
    assert_eq!(payload["sid"], FRESH);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_chat_stays_unknown_while_the_owner_is_pending() {
    // A caller not holding the chat, and the hook of another chat.
    let (f, relaycast) = fresh(true).await;
    detach_owner(&f);
    for (pid, table) in [
        (HOOK_PID + 1, holding(&f, FRESH)),
        (HOOK_PID, holding(&f, &sid())),
    ] {
        assert_eq!(admit(&f, pid, table).await, Err("cursor_chat_unknown"));
    }
    assert_eq!(
        accepted(
            &account(&f),
            &f.core,
            HOOK_PID,
            "not-a-cursor-chat",
            &holding(&f, FRESH)
        ),
        Err("cursor_chat_unknown")
    );
    nothing_registered(&f, &relaycast);

    // A chat Core's discovery does not list is not one it would register.
    let (f, relaycast) = fresh(false).await;
    detach_owner(&f);
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_chat_unknown")
    );
    nothing_registered(&f, &relaycast);
}

#[test]
fn the_refusal_tells_the_hook_and_the_chat_to_retry_shortly() {
    let error = refused("cursor_owner_pending");
    assert_eq!(
        (error.status, error.code.as_str()),
        (409, "cursor_owner_pending")
    );
    assert_eq!(error.message, OWNER_PENDING);
    assert!(OWNER_PENDING.contains("still verifying the signed-in owner"));
    assert!(OWNER_PENDING.contains("Retry this call shortly"));
    assert_eq!(refused("cursor_chat_unknown").message, REFUSED);
    let probe = std::path::Path::new("/opt/relay/agent-relay-probe");
    let told = super::super::super::stdio::message("cursor_owner_pending", probe, None);
    assert_eq!(told, OWNER_PENDING);
    assert!(!told.contains("whoami"));
}
