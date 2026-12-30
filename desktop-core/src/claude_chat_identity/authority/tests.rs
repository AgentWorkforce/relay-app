use super::*;
use agent_relay_node::relay::store::SessionKind;
use serde_json::json;

fn registration() -> Registration {
    serde_json::from_value(json!({
        "name":"native-chat-a",
        "agentID":"agent-a",
        "target":{"kind":"claude-cloud","id":"cse_01NativeSessionA"},
        "owner_input_generation":"registration-v1",
        "title":"A display title",
        "baseURL":"https://cast.example.invalid",
        "registeredAt":"2026-12-30T12:00:00Z",
        "workspaceKey":"fixture-workspace-key",
        "controlURL":"https://control.example.invalid",
        "machinePrefix":"fixture-machine",
        "addedBySession":false,
        "autoActivated":false
    }))
    .unwrap()
}

fn alias() -> AgentAlias {
    serde_json::from_value(json!({
        "name":"native-chat-renamed",
        "agentID":"alias-a",
        "token":"fixture-alias-token",
        "owner_input_generation":"alias-v1",
        "registeredAt":"2026-12-30T12:05:00Z"
    }))
    .unwrap()
}

fn token() -> Secret {
    Secret::new("fixture-own-token")
}

#[test]
fn registration_replaced_during_evidence_cannot_be_adopted() {
    let before = registration();
    let original = RegistrationIdentity::capture(&before, &token());
    assert!(original.matches(&before, &token()));

    // The same target remains live, but registration happened again while
    // the provider read was in flight. A target-only check accepts this.
    let mut replacement = before.clone();
    replacement.owner_input_generation = Some("registration-v2".into());
    assert_eq!(before.target, replacement.target);
    assert!(!original.matches(&replacement, &token()));

    replacement = before.clone();
    replacement.agent_id = "replacement-agent".into();
    replacement.registered_at = "2026-12-30T12:00:01Z".into();
    assert!(!original.matches(&replacement, &token()));
}

#[test]
fn original_registration_identity_and_route_must_all_remain_bound() {
    let original = registration();
    let captured = RegistrationIdentity::capture(&original, &token());
    let changes: &[(&str, fn(&mut Registration))] = &[
        ("name", |r| r.name = "replacement-name".into()),
        ("agent", |r| r.agent_id = "replacement-id".into()),
        ("target id", |r| r.target.id = "cse_01OtherSession".into()),
        ("target kind", |r| {
            r.target.kind = SessionKind::ClaudeTerminal
        }),
        ("generation", |r| r.owner_input_generation = None),
        ("time", |r| r.registered_at = "2026-12-30T12:00:01Z".into()),
        ("relay", |r| {
            r.base_url = "https://other.example.invalid".into()
        }),
        ("workspace", |r| {
            r.workspace_key = Some(Secret::new("other-key"))
        }),
        ("control", |r| r.control_url = None),
        ("machine", |r| {
            r.machine_prefix = Some("other-machine".into())
        }),
        ("route", |r| r.route_binding = Some("other-route".into())),
        ("registered target", |r| {
            r.registered_target = Some(Target::new(SessionKind::ClaudeCloud, "cse_01OtherSession"))
        }),
        ("clear", |r| r.cleared = Some(12)),
        ("archive", |r| {
            r.archived_at = Some("2026-12-30T12:00:02Z".into())
        }),
        ("manual lifetime", |r| r.added_by_session = Some(true)),
        ("automatic lifetime", |r| r.auto_activated = Some(true)),
    ];
    for (name, change) in changes {
        let mut current = original.clone();
        change(&mut current);
        assert!(!captured.matches(&current, &token()), "changed {name}");
    }
}

#[test]
fn own_token_rotation_is_not_a_registration_renewal() {
    let current = registration();
    let original = RegistrationIdentity::capture(&current, &token());
    assert!(!original.matches(&current, &Secret::new("rotated-own-token")));
}

#[test]
fn active_alias_swap_or_rotation_cannot_change_the_queued_sender() {
    let mut current = registration();
    let without_alias = RegistrationIdentity::capture(&current, &token());
    current.alias = Some(alias());
    assert!(!without_alias.matches(&current, &token()));

    let original = RegistrationIdentity::capture(&current, &token());
    let changes: &[(&str, fn(&mut AgentAlias))] = &[
        ("name", |a| a.name = "other-alias".into()),
        ("agent", |a| a.agent_id = "other-alias-id".into()),
        ("generation", |a| {
            a.owner_input_generation = Some("alias-v2".into())
        }),
        ("time", |a| a.registered_at = "2026-12-30T12:05:01Z".into()),
        ("token", |a| a.token = Secret::new("rotated-alias-token")),
    ];
    for (name, change) in changes {
        let mut replaced = current.clone();
        change(replaced.alias.as_mut().unwrap());
        assert!(
            !original.matches(&replaced, &token()),
            "changed alias {name}"
        );
    }
    current.alias = None;
    assert!(!original.matches(&current, &token()));
}

#[test]
fn stable_alias_uses_the_same_credential_core_will_send_with() {
    let mut current = registration();
    current.alias = Some(alias());
    let original = RegistrationIdentity::capture(&current, &token());
    let (sender, alias_token) = current.alias_credential().unwrap();
    assert_eq!(sender.name, "native-chat-renamed");
    assert_eq!(alias_token, Secret::new("fixture-alias-token"));
    // The comparison is against the original row, before Core resolves the
    // active alias. Substituting the alias view is a different registration.
    assert!(original.matches(&current, &token()));
    assert!(!original.matches(&sender, &alias_token));
}

#[test]
fn display_refresh_and_retired_alias_cleanup_do_not_replace_the_sender() {
    let mut current = registration();
    current.alias = Some(alias());
    current.retired_aliases = Some(vec![serde_json::from_value(json!({
        "alias": {
            "name":"old-name", "agentID":"old-id", "token":"fixture-old-token",
            "registeredAt":"2026-12-29T12:00:00Z"
        },
        "retiredAt":"2026-12-30T12:05:00Z"
    }))
    .unwrap()]);
    let original = RegistrationIdentity::capture(&current, &token());
    current.title = "A fresher display title".into();
    current.missing_since = Some("2026-12-30T12:06:00Z".into());
    current.retired_aliases = None;
    current.integration_channel_name = Some("renamed display channel".into());
    assert!(original.matches(&current, &token()));
}

#[test]
fn enrollment_recovery_and_spawn_identity_are_bound() {
    let mut current = registration();
    current.gate = Some(
        serde_json::from_value(json!({
            "recovery":"fixture-recovery", "expiresAt":"2026-12-30T14:00:00Z",
            "renewAt":"2026-12-30T13:30:00Z"
        }))
        .unwrap(),
    );
    current.spawn = Some(
        serde_json::from_value(json!({
            "nodeID":"node-a", "nodeName":"node-a", "invocationID":"invocation-a",
            "harness":"claude"
        }))
        .unwrap(),
    );
    let original = RegistrationIdentity::capture(&current, &token());
    let mut replaced = current.clone();
    replaced.gate.as_mut().unwrap().recovery = Some(Secret::new("other-recovery"));
    assert!(!original.matches(&replaced, &token()));
    replaced = current.clone();
    replaced.spawn.as_mut().unwrap().invocation_id = "invocation-b".into();
    assert!(!original.matches(&replaced, &token()));

    current.alias = Some(alias());
    current.alias.as_mut().unwrap().gate = current.gate.clone();
    let alias_original = RegistrationIdentity::capture(&current, &token());
    current
        .alias
        .as_mut()
        .unwrap()
        .gate
        .as_mut()
        .unwrap()
        .expires_at = "2026-12-30T15:00:00Z".into();
    assert!(!alias_original.matches(&current, &token()));
}
