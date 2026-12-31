//! What Cloud kept of an identity sync. Cloud answers 200 even when it keeps
//! none of the identities, and it holds this installation's attestation key
//! only while at least one identity verifies, so the log names each skipped
//! agent and Cloud's reason. Tokens and key material are never logged.
use serde_json::Value;

#[derive(Clone)]
pub(super) struct RefusedAgent {
    pub id: String,
    pub name: String,
}

/// One line: the identity count sent, whether the attestation key went with
/// them, Cloud's `synced` answer, and each skipped agent id with its reason.
pub(super) fn describe(body: &Value, response: &Value) -> String {
    let sent = body["identities"].as_array().map_or(0, Vec::len);
    let key = if body.get("attestation_key").is_some() {
        "with"
    } else {
        "without"
    };
    let synced = response
        .get("synced")
        .map_or("absent".into(), Value::to_string);
    let skipped: Vec<String> = response["skipped"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let field = |name: &str| entry[name].as_str().unwrap_or("?").to_owned();
            format!("{} ({})", field("agent_id"), field("reason"))
        })
        .collect();
    let skipped = if skipped.is_empty() {
        "none".to_owned()
    } else {
        skipped.join(", ")
    };
    format!(
        "[desktop-identity] sent {sent} identities {key} the attestation key; \
         Cloud synced: {synced}; skipped: {skipped}"
    )
}

/// To stderr and the core's `core.log`, which launchd does not discard.
pub(super) fn log(body: &Value, response: &Value) {
    let line = describe(body, response);
    agent_relay_node::relay::diagnostics::write(format_args!("{line}"));
}

/// A Cloud ownership refusal is not a removed registration. Give the person
/// a safe next step without implying that this sign-in owns the agent.
pub(super) fn refused_agents(body: &Value, response: &Value) -> Vec<RefusedAgent> {
    let Some(identities) = body["identities"].as_array() else {
        return Vec::new();
    };
    let Some(skipped) = response["skipped"].as_array() else {
        return Vec::new();
    };
    skipped
        .iter()
        .filter(|row| row["reason"] == "not_owned")
        .filter_map(|row| {
            let id = row["agent_id"].as_str()?;
            let name = identities
                .iter()
                .find(|identity| identity["agent_id"].as_str() == Some(id))?["name"]
                .as_str()?;
            Some(RefusedAgent {
                id: id.into(),
                name: name.into(),
            })
        })
        .collect()
}

pub(super) fn owner_refusal(refused: &[RefusedAgent]) -> Option<String> {
    if refused.is_empty() {
        return None;
    }
    let agents = refused
        .iter()
        .map(|agent| format!("@{}", agent.name))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "Cloud could not verify ownership of {agents} for this account. This sync did not remove the local registration or its message history. Ask a workspace owner or administrator to review it. This chat cannot be claimed automatically. For help with an audited resolution, contact https://agentrelay.com/support. Do not send agent tokens or workspace keys."
    ))
}

#[cfg(test)]
mod tests {
    use super::{describe, owner_refusal, refused_agents};
    use serde_json::json;

    #[test]
    fn a_skipped_sync_names_each_agent_and_reason_without_secrets() {
        let body = json!({
            "source_id": "source",
            "identities": [
                {"name": "a", "agent_id": "agent-a", "token": "secret-token-a"},
                {"name": "b", "agent_id": "agent-b", "token": "secret-token-b"},
            ],
            "attestation_key": {"kid": "kid", "public_key": "secret-key-material"},
        });
        let response = json!({"synced": 0, "skipped": [
            {"agent_id": "agent-a", "reason": "unverified"},
            {"agent_id": "agent-b", "reason": "not_owned"},
        ]});
        let line = describe(&body, &response);
        assert_eq!(
            line,
            "[desktop-identity] sent 2 identities with the attestation key; \
             Cloud synced: 0; skipped: agent-a (unverified), agent-b (not_owned)"
        );
        assert!(!line.contains("secret"));
    }

    #[test]
    fn an_empty_sync_without_a_key_says_so() {
        let line = describe(
            &json!({"source_id": "s", "identities": []}),
            &json!({"synced": true}),
        );
        assert_eq!(
            line,
            "[desktop-identity] sent 0 identities without the attestation key; \
             Cloud synced: true; skipped: none"
        );
    }

    #[test]
    fn an_owner_refusal_names_only_submitted_agents_and_never_their_tokens() {
        let body = json!({"identities": [
            {"agent_id": "agent-a", "name": "first", "token": "secret-token-a"},
            {"agent_id": "agent-b", "name": "second", "token": "secret-token-b"}
        ]});
        let response = json!({"skipped": [
            {"agent_id": "agent-a", "reason": "not_owned"},
            {"agent_id": "agent-b", "reason": "unverified"},
            {"agent_id": "other", "reason": "not_owned"}
        ]});
        let message = owner_refusal(&refused_agents(&body, &response)).unwrap();
        assert!(message.contains("@first"));
        assert!(message.contains("cannot be claimed automatically"));
        assert!(message.contains("https://agentrelay.com/support"));
        assert!(message.contains("Do not send agent tokens or workspace keys"));
        assert!(!message.contains("@second"));
        assert!(!message.contains("other"));
        assert!(!message.contains("secret"));
    }
}
