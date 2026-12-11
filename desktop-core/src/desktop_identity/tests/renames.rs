//! The identity sync follows a session's current name: a rename's alias is
//! synced, a replaced alias or an earlier registration is not, and no row of
//! another session is ever sent, renamed or dropped by this one.

use super::*;

fn alias(name: &str, agent_id: &str, token: &str) -> AgentAlias {
    AgentAlias {
        name: name.into(),
        agent_id: agent_id.into(),
        token: Secret::new(token),
        registered_at: iso8601_from_seconds(1.0),
        gate: None,
        owner_input_generation: None,
    }
}

fn plain(name: &str, agent_id: &str, token: &str) -> Value {
    json!({
        "name": name,
        "address": format!("{name}@test-desk-{agent_id}"),
        "agent_id": agent_id,
        "token": token,
    })
}

fn owner(user: &str) -> agent_relay_node::relay::cloud_session::AgentOwner {
    agent_relay_node::relay::cloud_session::AgentOwner {
        user_id: user.into(),
        workspace_id: Some(WORKSPACE.into()),
    }
}

/// The identities of the `index`th identity write.
fn sent(cloud: &FakeCloud, index: usize) -> Value {
    cloud.writes()[index].2.as_ref().unwrap()["identities"].clone()
}

#[tokio::test]
async fn a_rename_syncs_the_current_name_and_a_replaced_alias_is_dropped() {
    let (_temp, core, cloud) = core();
    let mut chat = registration("codex-api-delegated-task", "agent-1", KEY);
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(chat.clone(), Secret::new("auto-fixture")));
        })
        .unwrap();
    core.sync_desktop_identities().await;
    assert_eq!(
        sent(&cloud, 0),
        json!([plain("codex-api-delegated-task", "agent-1", "auto-fixture")])
    );

    // agents.rename {name, new_name}: the new name is the session's alias.
    chat.alias = Some(alias("layered-api", "agent-2", "lead-fixture"));
    core.store
        .update(|store| store.update(chat.clone()))
        .unwrap();
    core.sync_desktop_identities().await;
    assert_eq!(cloud.writes().len(), 2, "a rename is synced at once");
    assert_eq!(
        sent(&cloud, 1),
        json!([
            plain("codex-api-delegated-task", "agent-1", "auto-fixture"),
            plain("layered-api", "agent-2", "lead-fixture"),
        ])
    );

    // Renamed again: the replaced alias still forwards, but is not synced.
    chat.retired_aliases = Some(vec![RetiredAlias {
        alias: chat.alias.take().unwrap(),
        retired_at: iso8601_from_seconds(2.0),
    }]);
    chat.alias = Some(alias("layered-api-2", "agent-3", "next-fixture"));
    core.store
        .update(|store| store.update(chat.clone()))
        .unwrap();
    core.sync_desktop_identities().await;
    let body = sent(&cloud, 2);
    assert_eq!(
        body,
        json!([
            plain("codex-api-delegated-task", "agent-1", "auto-fixture"),
            plain("layered-api-2", "agent-3", "next-fixture"),
        ])
    );
    assert!(!body.to_string().contains("lead-fixture"));
}

#[tokio::test]
async fn a_session_registered_again_stops_syncing_its_old_address() {
    let (_temp, core, cloud) = core();
    let old = registration("lead", "agent-1", KEY);
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(old.clone(), Secret::new("old-fixture")));
            store.agent_owners.insert("agent-1".into(), owner("user-1"));
        })
        .unwrap();
    core.sync_desktop_identities().await;
    assert_eq!(
        sent(&cloud, 0),
        json!([plain("lead", "agent-1", "old-fixture")])
    );

    // agents.unregister, then the same session registers again: a new
    // Relaycast agent, so a new address.
    let again = Registration {
        agent_id: "agent-9".into(),
        ..old.clone()
    };
    core.store
        .update(|store| {
            store.remove("lead");
            assert!(store.add(again, Secret::new("new-fixture")));
        })
        .unwrap();
    core.sync_desktop_identities().await;

    let body = sent(&cloud, 1);
    assert_eq!(body, json!([plain("lead", "agent-9", "new-fixture")]));
    assert!(!body.to_string().contains("lead@test-desk-agent-1"));
    assert!(!body.to_string().contains("old-fixture"));
}

/// A headless lead's session rotation: the old session's name is released
/// (agents.unregister), Desktop auto-registers the fresh Codex thread, and
/// the lead renames that row to its name (agents.rename {name, new_name}).
#[tokio::test]
async fn an_auto_registered_row_renamed_to_the_lead_name_links_under_that_name() {
    let (_temp, core, cloud) = core();
    let mut previous = registration("codex-infra-delegated-task", "agent-1", KEY);
    previous.alias = Some(alias("layered-infra", "agent-2", "previous-lead-fixture"));
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(previous.clone(), Secret::new("previous-auto-fixture")));
        })
        .unwrap();
    *cloud.response.lock().unwrap() = Some(json!({"capabilities": {"native_session_identity": 1}}));
    core.sync_desktop_identities().await;

    let fresh = registration("codex-infra-delegated-task", "agent-3", KEY);
    core.store
        .update(|store| {
            store.remove("codex-infra-delegated-task");
            assert!(store.add(fresh.clone(), Secret::new("fresh-auto-fixture")));
        })
        .unwrap();
    core.sync_desktop_identities().await;
    let mut renamed = fresh.clone();
    renamed.alias = Some(alias("layered-infra", "agent-4", "fresh-lead-fixture"));
    core.store
        .update(|store| store.update(renamed.clone()))
        .unwrap();
    core.sync_desktop_identities().await;

    let writes = cloud.writes();
    assert_eq!(writes.len(), 3);
    let body = sent(&cloud, 2);
    let native = json!({"kind": "codex", "id": fresh.target.id});
    assert_eq!(
        body,
        json!([
            {
                "name": "codex-infra-delegated-task",
                "address": "codex-infra-delegated-task@test-desk-agent-3",
                "agent_id": "agent-3", "token": "fresh-auto-fixture",
                "native_session": native,
            },
            plain("layered-infra", "agent-4", "fresh-lead-fixture"),
        ])
    );
    // Nothing of the session that left: not its row, its lead address or
    // its native thread.
    let text = body.to_string();
    for gone in [
        "agent-1",
        "agent-2",
        "previous-auto-fixture",
        "previous-lead-fixture",
        previous.target.id.as_str(),
    ] {
        assert!(!text.contains(gone), "{gone} was synced");
    }
}

#[tokio::test]
async fn an_alias_another_session_here_answers_to_is_never_synced() {
    let (_temp, core, cloud) = core();
    // A store merged from two writers: another session already holds the
    // name this one was renamed to.
    let holder = registration("layered-api", "agent-1", KEY);
    let mut renamed = registration("codex-api-delegated-task", "agent-2", KEY);
    renamed.alias = Some(alias("layered-api", "agent-3", "clashing-fixture"));
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(holder.clone(), Secret::new("holder-fixture")));
            assert!(store.add(renamed.clone(), Secret::new("auto-fixture")));
        })
        .unwrap();

    core.sync_desktop_identities().await;

    let body = sent(&cloud, 0);
    assert_eq!(
        body,
        json!([
            plain("layered-api", "agent-1", "holder-fixture"),
            plain("codex-api-delegated-task", "agent-2", "auto-fixture"),
        ])
    );
    assert!(!body.to_string().contains("clashing-fixture"));
}

#[tokio::test]
async fn an_alias_holding_another_sessions_agent_is_never_synced() {
    let (_temp, core, cloud) = core();
    let other = registration("other-session", "agent-1", KEY);
    let mut renamed = registration("codex-api-delegated-task", "agent-2", KEY);
    renamed.alias = Some(alias("layered-api", "agent-1", "borrowed-fixture"));
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(other, Secret::new("other-fixture")));
            assert!(store.add(renamed, Secret::new("auto-fixture")));
        })
        .unwrap();

    core.sync_desktop_identities().await;

    let body = sent(&cloud, 0);
    assert_eq!(
        body,
        json!([
            plain("other-session", "agent-1", "other-fixture"),
            plain("codex-api-delegated-task", "agent-2", "auto-fixture"),
        ])
    );
    assert!(!body.to_string().contains("borrowed-fixture"));
}

#[tokio::test]
async fn an_alias_recorded_for_another_person_is_never_synced() {
    let (_temp, core, cloud) = core();
    let mut mine = registration("codex-api-delegated-task", "agent-1", KEY);
    mine.alias = Some(alias("layered-api", "agent-2", "foreign-alias-fixture"));
    let mut theirs = registration("their-session", "agent-3", KEY);
    theirs.alias = Some(alias("their-lead", "agent-4", "their-alias-fixture"));
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(mine, Secret::new("mine-fixture")));
            store.agent_owners.insert("agent-1".into(), owner("user-1"));
            store.agent_owners.insert("agent-2".into(), owner("user-2"));
            // A renamed session recorded for someone else: neither name.
            assert!(store.add(theirs, Secret::new("theirs-fixture")));
            store.agent_owners.insert("agent-3".into(), owner("user-2"));
        })
        .unwrap();

    core.sync_desktop_identities().await;

    let body = sent(&cloud, 0);
    assert_eq!(
        body,
        json!([plain("codex-api-delegated-task", "agent-1", "mine-fixture")])
    );
    let text = body.to_string();
    for foreign in [
        "foreign-alias-fixture",
        "theirs-fixture",
        "their-alias-fixture",
    ] {
        assert!(!text.contains(foreign), "{foreign} was synced");
    }
}

#[tokio::test]
async fn a_link_made_with_the_current_name_counts_for_the_session() {
    let (_temp, core, cloud) = core();
    let mut renamed = registration("codex-api-delegated-task", "agent-1", KEY);
    renamed.registered_at = "2026-10-15T15:00:00Z".into();
    renamed.alias = Some(alias("layered-api", "agent-2", "lead-fixture"));
    let mut clashing = registration("codex-web-delegated-task", "agent-3", KEY);
    clashing.alias = Some(alias("layered-api-old", "agent-4", "clash-fixture"));
    let holder = registration("layered-api-old", "agent-5", KEY);
    core.store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(holder, Secret::new("holder-fixture")));
            assert!(store.add(renamed, Secret::new("auto-fixture")));
            assert!(store.add(clashing, Secret::new("web-fixture")));
        })
        .unwrap();
    *cloud.response.lock().unwrap() = Some(json!({"identities": [
        {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T14:00:00.000Z"},
        {"agent_id": "agent-2", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00.000Z"},
        {"agent_id": "agent-4", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:06:00.000Z"},
    ]}));

    core.sync_desktop_identities().await;

    // The later of the two links answers for the session.
    assert_eq!(
        core.mcp_linked_at("agent-1"),
        Some("2026-10-15T15:05:00.000Z".into())
    );
    assert_eq!(
        access(&core, "codex-api-delegated-task"),
        McpAccess::Declared
    );
    // An alias another session holds lends this one no link.
    assert_eq!(core.mcp_linked_at("agent-3"), None);
}
