use super::*;

const URL: &str = "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions";

/// The current entry's settings once those of the previous one are added.
fn merged(current: &str, previous: &str) -> Option<Item> {
    let text = format!(
        "[mcp_servers.current]\nurl = '{URL}'\n{current}\n[mcp_servers.previous]\nurl = '{URL}/'\n{previous}\n"
    );
    let document = text.parse::<DocumentMut>().unwrap();
    let servers = document["mcp_servers"].as_table_like().unwrap();
    let aliases = ["current".to_string(), "previous".to_string()];
    retained_settings(servers, "current", &aliases, |_| true).map(Option::unwrap)
}

fn mode<'a>(entry: &'a Item, tool: &str) -> Option<&'a str> {
    entry
        .get("tools")?
        .get(tool)?
        .get("approval_mode")?
        .as_str()
}

/// Relay never writes this approval, so it is the person's current choice.
#[test]
fn a_current_approval_relay_does_not_write_outlives_a_previous_default() {
    let entry = merged(
        "tools.subscribe_relay_channel.approval_mode = 'approve'\ntools.send_relay_message.approval_mode = 'approve'",
        "default_tools_approval_mode = 'prompt'\ntools.subscribe_relay_channel.approval_mode = 'prompt'",
    )
    .unwrap();
    assert_eq!(mode(&entry, "subscribe_relay_channel"), Some("approve"));
    assert_eq!(mode(&entry, "send_relay_message"), None);
    assert_eq!(
        entry["default_tools_approval_mode"].as_str(),
        Some("prompt")
    );
}

/// Each current default with each previous approval of one tool, and what
/// then applies to it: Codex's `AppToolApproval::restrict_to`.
#[test]
fn a_previous_approval_restricts_the_current_default_and_never_loosens_it() {
    for (default, previous, applies) in [
        ("approve", "approve", "approve"),
        ("approve", "auto", "auto"),
        ("approve", "writes", "writes"),
        ("approve", "prompt", "prompt"),
        ("auto", "approve", "auto"),
        ("auto", "auto", "auto"),
        ("auto", "writes", "prompt"),
        ("auto", "prompt", "prompt"),
        ("writes", "approve", "writes"),
        ("writes", "auto", "prompt"),
        ("writes", "writes", "writes"),
        ("writes", "prompt", "prompt"),
        ("prompt", "approve", "prompt"),
        ("prompt", "auto", "prompt"),
        ("prompt", "writes", "prompt"),
        ("prompt", "prompt", "prompt"),
    ] {
        for tool in ["send_relay_message", "subscribe_relay_channel"] {
            let entry = merged(
                &format!("default_tools_approval_mode = '{default}'"),
                &format!(
                    "tools.{tool} = {{ approval_mode = '{previous}', output_token_limit = 1024 }}"
                ),
            )
            .unwrap();
            assert_eq!(
                mode(&entry, tool).unwrap_or(default),
                applies,
                "{default} with a previous {previous} of {tool}"
            );
            assert_eq!(
                entry["tools"][tool]["output_token_limit"].as_integer(),
                Some(1024),
                "the setting beside it is kept"
            );
        }
    }
    let entry = merged(
        "default_tools_approval_mode = 'prompt'",
        "tools.join_relay.approval_mode = 'approve'",
    )
    .unwrap();
    assert!(entry["tools"].get("join_relay").is_none());
    let entry = merged(
        "default_tools_approval_mode = 'prompt'",
        "tools.join_relay.approval_mode = 'prompt'",
    )
    .unwrap();
    assert_eq!(mode(&entry, "join_relay"), Some("prompt"));
}

/// With no default, Relay's own approval yields to any other, and a tool
/// with no approval takes the previous one.
#[test]
fn a_previous_approval_applies_where_only_relay_approved() {
    for previous in ["auto", "writes", "prompt"] {
        let old = format!("tools.send_relay_message.approval_mode = '{previous}'");
        for current in ["", "tools.send_relay_message.approval_mode = 'approve'"] {
            let entry = merged(current, &old).unwrap();
            assert_eq!(mode(&entry, "send_relay_message"), Some(previous));
        }
        let entry = merged("tools.send_relay_message.approval_mode = 'writes'", &old).unwrap();
        assert_eq!(mode(&entry, "send_relay_message"), Some("writes"));
    }
    let entry = merged(
        "",
        "tools.subscribe_relay_channel.approval_mode = 'approve'",
    )
    .unwrap();
    assert_eq!(mode(&entry, "subscribe_relay_channel"), Some("approve"));
}

/// Relay adds its approval to a tool table the person already has.
#[test]
fn a_written_approval_beside_another_setting_yields_too() {
    let current =
        "tools.send_relay_message = { output_token_limit = 9, approval_mode = 'approve' }";
    let entry = merged(
        current,
        "tools.send_relay_message = { output_token_limit = 1024, approval_mode = 'prompt' }",
    )
    .unwrap();
    assert_eq!(mode(&entry, "send_relay_message"), Some("prompt"));
    assert_eq!(
        entry["tools"]["send_relay_message"]["output_token_limit"].as_integer(),
        Some(9)
    );
    let entry = merged(current, "default_tools_approval_mode = 'prompt'").unwrap();
    assert_eq!(mode(&entry, "send_relay_message"), None);
}

/// Both lists are the person's own, and the current one is the newer.
#[test]
fn the_current_default_and_enabled_tools_replace_the_previous_ones() {
    let entry = merged(
        "default_tools_approval_mode = 'approve'\nenabled_tools = ['join_relay', 'relay_status']",
        "default_tools_approval_mode = 'prompt'\nenabled_tools = ['join_relay']",
    )
    .unwrap();
    assert_eq!(
        entry["default_tools_approval_mode"].as_str(),
        Some("approve")
    );
    assert_eq!(entry["enabled_tools"].as_array().unwrap().len(), 2);
}

#[test]
fn settings_codex_cannot_read_are_not_merged() {
    let good = "disabled_tools = ['spawn_relay_agent']";
    for bad in [
        "disabled_tools = false",
        "disabled_tools = 'spawn_relay_agent'",
        "disabled_tools = [42, 'spawn_relay_agent']",
        "enabled_tools = 'join_relay'",
        "default_tools_approval_mode = 1",
        "tools = []",
        "tools.join_relay = 'prompt'",
        "tools.join_relay.approval_mode = true",
    ] {
        assert!(merged(bad, good).is_none(), "current: {bad}");
        assert!(merged(good, bad).is_none(), "previous: {bad}");
    }
    assert!(merged(good, good).is_some());
}

/// With nothing to merge it moves as it is.
#[test]
fn a_lone_previous_entry_keeps_its_settings_unread() {
    let document = "[mcp_servers.previous]\ndisabled_tools = [42]\n"
        .parse::<DocumentMut>()
        .unwrap();
    let servers = document["mcp_servers"].as_table_like().unwrap();
    let entry = retained_settings(servers, "current", &["previous".into()], |_| true)
        .flatten()
        .unwrap();
    assert_eq!(entry["disabled_tools"][0].as_integer(), Some(42));
    assert!(retained_settings(servers, "current", &[], |_| true)
        .unwrap()
        .is_none());
}
