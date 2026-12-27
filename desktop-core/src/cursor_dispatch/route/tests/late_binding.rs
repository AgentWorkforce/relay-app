//! A new Cursor chat's first identity call before Core can register a chat
//! for the signed-in person: the Cloud workspace's account binding or the
//! attached install's person has not landed yet. Relay registers a Desktop
//! chat on a Cloud workspace only for the owner its binding names
//! (`desktop_registration_owner`). Each call is refused, without creating
//! an agent, and the first call after both land puts the chat on the
//! relay: nothing stays refused.
use super::fresh_chat::{admit, cursor_registrations, fresh, signed_in, Discovery, Relaycast, FRESH};
use super::routes::{holding, HOOK_PID};
use super::*;
use crate::attestation_route::tests::{fixture_with, WORKSPACE};

const NEGOTIATED: &str = r#"{"native_session_identity":1,"cursor_session_attestation":1}"#;

/// A fresh sign-in before its workspace binding lands: the binding has not
/// been saved and no install is attached. Cloud's identity read needs the
/// binding, so Cursor's calls are not attested yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_binding_that_lands_after_the_first_identity_call_admits_the_next() {
    let relaycast = Relaycast::start().await;
    let f = fixture_with(|_| Arc::new(Discovery(true)));
    let url = relaycast.url.clone();
    f.core
        .store
        .update(|store| {
            let cloud = store.cloud.as_mut().unwrap();
            cloud.base_url = url;
            cloud.account_workspace_id = None;
        })
        .unwrap();
    f.core.rediscover_workspace();
    f.negotiate(serde_json::from_str(NEGOTIATED).unwrap()).await;
    let f = cursor_selected(f);
    assert!(!attesting(&account(&f), &f.core));

    // The first call is refused with the class that tells Cursor's hook the
    // calls are not attested, before any registration is tried.
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_attestation_unavailable")
    );
    assert!(cursor_registrations(&f).is_empty());
    assert_eq!(relaycast.registrations(), 0);
    assert!(f.core.store.read(|store| store.agent_owners.is_empty()));

    // Sign-in saves the binding and attaches the install; the identity read
    // that follows records Cloud's Cursor capability.
    f.core
        .store
        .update(|store| store.cloud.as_mut().unwrap().account_workspace_id = Some(WORKSPACE.into()))
        .unwrap();
    *f.cloud.owner.lock().unwrap() = Some(signed_in());
    f.negotiate(serde_json::from_str(NEGOTIATED).unwrap()).await;
    assert!(attesting(&account(&f), &f.core));

    assert_eq!(admit(&f, HOOK_PID, holding(&f, FRESH)).await, Ok(()));
    let registered = cursor_registrations(&f);
    assert_eq!(registered.len(), 1);
    assert_eq!(relaycast.registrations(), 1);
    assert_eq!(
        f.core
            .store
            .read(|store| store.owner_of(&registered[0].agent_id).cloned()),
        Some(signed_in())
    );
}

/// Cursor's calls are attested for the bound workspace, but the install,
/// and with it the owner, is not attached: a restarted core before it finds
/// its install again. Relay refuses the registration as owner pending; the
/// call is refused as `cursor_owner_pending`, so Cursor retries, without an
/// agent, and the next call after the install attaches registers the chat.
#[tokio::test(flavor = "multi_thread")]
async fn an_owner_that_attaches_after_the_first_identity_call_admits_the_next() {
    let (f, relaycast) = fresh(true).await;
    *f.cloud.owner.lock().unwrap() = None;
    assert!(attesting(&account(&f), &f.core));

    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_owner_pending")
    );
    assert!(cursor_registrations(&f).is_empty());
    assert_eq!(relaycast.registrations(), 0);
    assert!(f.core.store.read(|store| store.agent_owners.is_empty()));
    // A retry before the owner attaches is refused the same way: nothing
    // ownerless is created meanwhile.
    assert_eq!(
        admit(&f, HOOK_PID, holding(&f, FRESH)).await,
        Err("cursor_owner_pending")
    );
    assert_eq!(relaycast.registrations(), 0);

    *f.cloud.owner.lock().unwrap() = Some(signed_in());
    assert_eq!(admit(&f, HOOK_PID, holding(&f, FRESH)).await, Ok(()));
    let registered = cursor_registrations(&f);
    assert_eq!(registered.len(), 1);
    assert_eq!(relaycast.registrations(), 1);
    assert_eq!(
        f.core
            .store
            .read(|store| store.owner_of(&registered[0].agent_id).cloned()),
        Some(signed_in())
    );
}
