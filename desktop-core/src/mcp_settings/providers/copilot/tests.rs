use super::*;
fn config(helper: PathBuf) -> HostedConfig {
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "synthetic-workspace".into(),
        account_id: "synthetic-user".into(),
    };
    HostedConfig {
        endpoint: binding.endpoint().unwrap(),
        headers: BTreeMap::from([(
            "Authorization".into(),
            "Bearer synthetic-provider-grant".into(),
        )]),
        bearer_token_file: None,
        copilot_stdio: Some(CopilotStdio {
            command: helper,
            args: crate::copilot_dispatch::peer::arguments(&binding, false, None).unwrap(),
        }),
        cursor_stdio: None,
        antigravity_stdio: None,
    }
}

#[test]
fn native_timeout_outlasts_the_bridge_without_changing_other_transports() {
    let hosted = config(PathBuf::from("/synthetic/helper"));
    let native = hosted.entry(Provider::CopilotHarness);
    assert_eq!(native["timeout"], 180_000);
    assert!(
        native["timeout"].as_u64().unwrap() as u128
            > crate::copilot_dispatch::LOCAL_RESPONSE_BUDGET.as_millis()
    );
    assert!(hosted.entry(Provider::Copilot).get("timeout").is_none());
    let mut http = hosted;
    http.copilot_stdio = None;
    assert!(http
        .entry(Provider::CopilotHarness)
        .get("timeout")
        .is_none());
}

#[test]
fn legacy_owned_stdio_migrates_timeout_idempotently_and_rolls_back_exactly() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("managed-helper");
    let hosted = config(helper.clone());
    let file = ProviderFile::new(Provider::CopilotHarness, home.path().join("config.json"))
        .with_copilot_helper(helper);
    let mut legacy = hosted.entry(Provider::CopilotHarness);
    legacy.as_object_mut().unwrap().remove("timeout");
    let original = json!({"mcpServers":{"agentrelay":legacy,
        "other":{"command":"other","timeout":12}},"userSetting":true})
    .to_string();
    fs::write(&file.path, &original).unwrap();
    private_fs::set_mode(&file.path, 0o600).unwrap();
    let inspection = file.inspect(Some(&hosted)).unwrap();
    assert!(inspection.present && !inspection.configured);
    let backup = file.copilot_backup(&hosted).unwrap();
    file.install(&hosted).unwrap();
    assert!(file.inspect(Some(&hosted)).unwrap().configured);
    let installed = fs::read_to_string(&file.path).unwrap();
    let root: Value = serde_json::from_str(&installed).unwrap();
    assert_eq!(root["mcpServers"]["agentrelay"]["timeout"], 180_000);
    assert_eq!(
        root["mcpServers"]["other"],
        json!({"command":"other","timeout":12})
    );
    assert_eq!(root["userSetting"], true);
    assert!(private_fs::private_to_owner(
        &fs::metadata(&file.path).unwrap(),
        0o077
    ));
    file.install(&hosted).unwrap();
    assert_eq!(fs::read_to_string(&file.path).unwrap(), installed);
    backup.restore(&hosted).unwrap();
    assert_eq!(fs::read_to_string(&file.path).unwrap(), original);
}

#[test]
fn timeout_is_part_of_exact_entry_verification_not_an_ownership_marker() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("managed-helper");
    let hosted = config(helper.clone());
    let expected = hosted.entry(Provider::CopilotHarness);
    for timeout in [json!(60_000), json!("180000"), Value::Null] {
        let mut changed = expected.clone();
        changed["timeout"] = timeout;
        assert!(!entry_matches(&changed, &expected));
    }
    let file = ProviderFile::new(Provider::CopilotHarness, home.path().join("config.json"))
        .with_copilot_helper(helper);
    let mut foreign = expected;
    foreign["command"] = json!(home.path().join("foreign-helper"));
    foreign.as_object_mut().unwrap().remove("timeout");
    let original = json!({"mcpServers":{"agentrelay":foreign}}).to_string();
    fs::write(&file.path, &original).unwrap();
    assert!(file.install(&hosted).is_err());
    assert_eq!(fs::read_to_string(&file.path).unwrap(), original);
}

#[test]
fn hardlinked_stdio_command_preserves_exact_binding_and_refuses_copies() {
    let home = tempfile::tempdir().unwrap();
    let main = home.path().join("helper main");
    let alias = home.path().join("helper alias");
    let copy = home.path().join("helper copy");
    fs::write(&main, "synthetic helper").unwrap();
    fs::hard_link(&main, &alias).unwrap();
    fs::copy(&main, &copy).unwrap();
    let hosted = config(alias.clone());
    let file = ProviderFile::new(Provider::CopilotHarness, home.path().join("config.json"))
        .with_copilot_helper(alias);
    let mut entry = hosted.entry(Provider::CopilotHarness);
    entry["command"] = json!(main);
    let original = json!({"mcpServers":{"agentrelay":entry}}).to_string();
    fs::write(&file.path, &original).unwrap();
    private_fs::set_mode(&file.path, 0o600).unwrap();
    let inspection = file.inspect(Some(&hosted)).unwrap();
    assert!(inspection.present && inspection.configured);
    assert_eq!(fs::read_to_string(&file.path).unwrap(), original);
    let mut changed = entry.clone();
    changed["args"][2] = json!("https://other.example");
    fs::write(
        &file.path,
        json!({"mcpServers":{"agentrelay":changed}}).to_string(),
    )
    .unwrap();
    assert!(!file.inspect(Some(&hosted)).unwrap().configured);
    changed = entry;
    changed["command"] = json!(copy);
    fs::write(
        &file.path,
        json!({"mcpServers":{"agentrelay":changed}}).to_string(),
    )
    .unwrap();
    let inspection = file.inspect(Some(&hosted)).unwrap();
    assert!(!inspection.present && !inspection.configured);
    assert!(file.install(&hosted).is_err());
}
#[test]
fn copied_marker_does_not_own_foreign_command_or_authorize_its_replacement() {
    let home = tempfile::tempdir().unwrap();
    let current = home.path().join("managed-current-helper");
    let hosted = config(current.clone());
    let file = ProviderFile::new(Provider::CopilotHarness, home.path().join("config.json"))
        .with_copilot_helper(current);
    let mut foreign = hosted.entry(Provider::CopilotHarness);
    foreign["command"] = json!(home.path().join("foreign-helper"));
    let original =
        json!({"mcpServers":{"agentrelay":foreign,"other":{"command":"other"}}}).to_string();
    fs::write(&file.path, &original).unwrap();
    assert!(!file.inspect(Some(&hosted)).unwrap().present);
    assert!(file.install(&hosted).is_err());
    file.remove(Some(&hosted.endpoint)).unwrap();
    assert_eq!(fs::read_to_string(&file.path).unwrap(), original);
}
#[test]
fn current_and_deleted_old_managed_helpers_migrate_remove_and_rollback_without_foreign_loss() {
    let home = tempfile::tempdir().unwrap();
    let hosted = config(home.path().join("current-helper"));
    let file = ProviderFile::new(Provider::CopilotHarness, home.path().join("config.json"))
        .with_copilot_helper(hosted.copilot_stdio.as_ref().unwrap().command.clone());
    let mut old = hosted.entry(Provider::CopilotHarness);
    old["command"] = json!(home.path().join(".local/bin/agent-relay-probe"));
    let original =
        json!({"mcpServers":{"agent-relay":old,"other":{"command":"other"}}}).to_string();
    fs::write(&file.path, &original).unwrap();
    let backup = file.copilot_backup(&hosted).unwrap();
    file.install(&hosted).unwrap();
    assert!(file.inspect(Some(&hosted)).unwrap().configured);
    let mut current: Value =
        serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    let mut foreign = hosted.entry(Provider::CopilotHarness);
    foreign["command"] = json!(home.path().join("foreign-helper"));
    current["mcpServers"]["concurrent-foreign"] = foreign.clone();
    fs::write(&file.path, current.to_string()).unwrap();
    backup.restore(&hosted).unwrap();
    let restored: Value = serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    assert_eq!(restored["mcpServers"]["agent-relay"], old);
    assert_eq!(restored["mcpServers"]["concurrent-foreign"], foreign);
    file.remove(Some(&hosted.endpoint)).unwrap();
    let result: Value = serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    assert_eq!(result["mcpServers"]["concurrent-foreign"], foreign);
    assert!(result["mcpServers"].get("agent-relay").is_none());
}

#[test]
fn cursor_helper_entries_are_managed_only_in_their_exact_shape() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("helper");
    fs::write(&helper, "synthetic helper").unwrap();
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "synthetic-workspace".into(),
        account_id: "synthetic-user".into(),
    };
    let endpoint = binding.endpoint().unwrap();
    let socket = home.path().join("relay.sock");
    let entry = |args: Vec<String>| json!({"command": helper, "args": args});
    let managed = |entry: &Value| managed_cursor_stdio(entry, Some(&endpoint), Some(&helper));
    let plain = crate::cursor_dispatch::arguments(&binding, false, None);
    assert!(managed(&entry(plain.clone())));
    assert!(managed(&entry(crate::cursor_dispatch::arguments(
        &binding,
        true,
        Some(&socket)
    ))));
    assert!(!managed_cursor_stdio(
        &entry(plain.clone()),
        Some("https://agentrelay.com/elsewhere"),
        Some(&helper)
    ));
    let mut typed = entry(plain.clone());
    typed["type"] = json!("stdio");
    assert!(!managed(&typed), "Cursor's entry has no other members");
    let mut relative = plain.clone();
    relative.extend(["--socket".into(), "relay.sock".into()]);
    assert!(!managed(&entry(relative)));
    let mut reordered = plain.clone();
    reordered.swap(1, 3);
    reordered.swap(2, 4);
    assert!(!managed(&entry(reordered)));
    let mut extra = plain;
    extra.push("--verbose".into());
    assert!(!managed(&entry(extra)));
    assert!(!managed(
        &json!({"command": "helper", "args": crate::cursor_dispatch::arguments(&binding, false, None)})
    ));
}

#[test]
fn copilot_helper_entries_take_a_profile_socket_only_in_their_exact_shape() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("helper");
    fs::write(&helper, "synthetic helper").unwrap();
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "synthetic-workspace".into(),
        account_id: "synthetic-user".into(),
    };
    let endpoint = binding.endpoint().unwrap();
    let socket = home.path().join("relay.sock");
    let other = home.path().join("other").join("relay.sock");
    let entry = |args: Vec<String>| {
        let mut entry = config(helper.clone()).entry(Provider::CopilotHarness);
        entry["args"] = json!(args);
        entry
    };
    // This build is the site profile build whose session socket is `socket`.
    let managed =
        |entry: &Value| managed_stdio(entry, Some(&endpoint), Some(&helper), Some(&socket));
    // Agent Relay's own build names no socket.
    let stock = |entry: &Value| managed_stdio(entry, Some(&endpoint), Some(&helper), None);
    let arguments =
        |dev, socket| crate::copilot_dispatch::peer::arguments(&binding, dev, socket).unwrap();
    let plain = arguments(false, None);
    assert!(managed(&entry(arguments(false, Some(&socket)))));
    assert!(managed(&entry(arguments(true, Some(&socket)))));
    // This build's own helper wrote no socket before profile builds named
    // theirs: that entry is still this build's, to rewrite or remove.
    assert!(managed(&entry(plain.clone())));
    assert!(managed(&entry(arguments(true, None))));
    // Another build's entries: the public app's (no socket, at the public
    // app's helper path) and another profile's (a different socket) are
    // never this profile's.
    let public = home
        .path()
        .join("Agent Relay.app/Contents/Helpers/Agent Relay Helper");
    let public_entry = |args: Vec<String>| {
        let mut entry = entry(args);
        entry["command"] = json!(public.to_str().unwrap());
        entry
    };
    assert!(!managed(&public_entry(plain.clone())));
    assert!(!managed(&public_entry(arguments(true, None))));
    assert!(!managed(&entry(arguments(false, Some(&other)))));
    assert!(!managed(&entry(arguments(true, Some(&other)))));
    // The public app keeps exactly its previous rule: no socket only.
    assert!(stock(&entry(plain.clone())));
    assert!(stock(&entry(arguments(true, None))));
    assert!(!stock(&entry(arguments(false, Some(&socket)))));
    assert!(!stock(&entry(arguments(true, Some(&other)))));
    assert!(!managed_stdio(
        &entry(arguments(false, Some(&socket))),
        Some("https://agentrelay.com/elsewhere"),
        Some(&helper),
        Some(&socket)
    ));
    let mut relative = plain.clone();
    relative.extend(["--socket".into(), "relay.sock".into()]);
    assert!(!managed(&entry(relative.clone())));
    assert!(!managed_stdio(
        &entry(relative),
        Some(&endpoint),
        Some(&helper),
        Some(Path::new("relay.sock"))
    ));
    let mut repeated = arguments(false, Some(&socket));
    repeated.extend(["--socket".into(), socket.to_string_lossy().into_owned()]);
    assert!(!managed(&entry(repeated)));
    let mut missing = plain.clone();
    missing.push("--socket".into());
    assert!(!managed(&entry(missing.clone())));
    assert!(!stock(&entry(missing)));
    let mut dev_first = arguments(true, None);
    dev_first.extend(["--socket".into(), socket.to_string_lossy().into_owned()]);
    assert!(!managed(&entry(dev_first)), "--socket comes before --dev");
    let mut extra = arguments(false, Some(&socket));
    extra.push("--verbose".into());
    assert!(!managed(&entry(extra)));
    let mut cursor = arguments(false, Some(&socket));
    cursor[0] = "cursor-mcp".into();
    assert!(!managed(&entry(cursor)));
}

/// A Copilot configuration as the build with session socket `socket` (`None`
/// for Agent Relay's own build) writes it.
fn profile_config(helper: &Path, socket: Option<&Path>) -> HostedConfig {
    let mut hosted = config(helper.to_path_buf());
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "synthetic-workspace".into(),
        account_id: "synthetic-user".into(),
    };
    hosted.copilot_stdio.as_mut().unwrap().args =
        crate::copilot_dispatch::peer::arguments(&binding, false, socket).unwrap();
    hosted
}

fn servers_of(path: &Path) -> Map<String, Value> {
    let root: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    root["mcpServers"].as_object().unwrap().clone()
}

/// Two builds installed side by side (a site profile co-brand build and the
/// public app, or two profiles) share Copilot's `mcp-config.json`. Each sets
/// up and removes only its own helper entry; the other's stays byte-for-byte.
#[test]
fn a_build_never_rewrites_or_removes_another_builds_copilot_helper_entry() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("helper");
    fs::write(&helper, "synthetic helper").unwrap();
    let a_socket = home.path().join("a").join("relay.sock");
    let b_socket = home.path().join("b").join("relay.sock");
    let path = home.path().join("mcp-config.json");
    let file = |socket: Option<&Path>| {
        ProviderFile::new(Provider::CopilotHarness, path.clone())
            .with_copilot_helper(helper.clone())
            .with_copilot_socket(socket.map(Path::to_path_buf))
    };
    let a = file(Some(&a_socket));
    let a_hosted = profile_config(&helper, Some(&a_socket));
    let write = |text: &str| {
        fs::write(&path, text).unwrap();
        private_fs::set_mode(&path, 0o600).unwrap();
    };
    // The public app's helper is its own, at the public app's path.
    let public = home
        .path()
        .join("Agent Relay.app/Contents/Helpers/Agent Relay Helper");
    fs::create_dir_all(public.parent().unwrap()).unwrap();
    fs::write(&public, "public helper").unwrap();

    for (b_socket, b_helper, label) in [
        (Some(b_socket.as_path()), &helper, "profile B"),
        (None, &public, "public app"),
    ] {
        let b_entry = profile_config(b_helper, b_socket).entry(Provider::CopilotHarness);
        let b = ProviderFile::new(Provider::CopilotHarness, path.clone())
            .with_copilot_helper(b_helper.clone())
            .with_copilot_socket(b_socket.map(Path::to_path_buf));
        let b_hosted = profile_config(b_helper, b_socket);

        // B's entry holds Copilot's `agentrelay` name: A refuses to take it
        // over and its removal leaves the file byte-for-byte.
        let original = serde_json::to_string_pretty(&json!({"mcpServers":{
            COPILOT_MCP_SERVER: b_entry.clone(),
            "other": {"command": "other"}}}))
        .unwrap();
        write(&original);
        let inspection = a.inspect(Some(&a_hosted)).unwrap();
        assert!(!inspection.present && !inspection.configured, "{label}");
        assert!(a.install(&a_hosted).is_err(), "{label}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original, "{label}");
        a.remove(Some(&a_hosted.endpoint)).unwrap();
        a.remove(None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original, "{label}");
        // B still owns, updates and removes its own entry.
        assert!(b.inspect(Some(&b_hosted)).unwrap().configured, "{label}");
        b.remove(Some(&b_hosted.endpoint)).unwrap();
        assert!(
            !servers_of(&path).contains_key(COPILOT_MCP_SERVER),
            "{label}"
        );

        // A's own (stale) entry beside B's entry under another name: A
        // rewrites and later removes only its own; B's is untouched.
        let mut stale = a_hosted.entry(Provider::CopilotHarness);
        stale.as_object_mut().unwrap().remove("timeout");
        let original = serde_json::to_string_pretty(&json!({"mcpServers":{
            COPILOT_MCP_SERVER: stale,
            "agentrelay-b": b_entry.clone()}}))
        .unwrap();
        write(&original);
        assert!(a.inspect(Some(&a_hosted)).unwrap().present, "{label}");
        a.install(&a_hosted).unwrap();
        let servers = servers_of(&path);
        assert_eq!(
            servers[COPILOT_MCP_SERVER],
            a_hosted.entry(Provider::CopilotHarness),
            "{label}"
        );
        assert_eq!(servers["agentrelay-b"], b_entry, "{label}");
        assert!(a.inspect(Some(&a_hosted)).unwrap().configured, "{label}");
        a.remove(Some(&a_hosted.endpoint)).unwrap();
        let servers = servers_of(&path);
        assert!(!servers.contains_key(COPILOT_MCP_SERVER), "{label}");
        assert_eq!(servers["agentrelay-b"], b_entry, "{label}");
        assert_eq!(servers.len(), 1, "{label}");
    }
}

/// Agent Relay's own build (no session socket) keeps its behaviour: it
/// updates and removes its own entry and leaves a profile build's alone.
#[test]
fn the_public_app_still_owns_only_its_own_copilot_helper_entry() {
    let home = tempfile::tempdir().unwrap();
    let helper = home.path().join("helper");
    fs::write(&helper, "synthetic helper").unwrap();
    let path = home.path().join("mcp-config.json");
    let public = ProviderFile::new(Provider::CopilotHarness, path.clone())
        .with_copilot_helper(helper.clone())
        .with_copilot_socket(None);
    let hosted = profile_config(&helper, None);
    assert_eq!(
        hosted.entry(Provider::CopilotHarness),
        config(helper.clone()).entry(Provider::CopilotHarness)
    );
    let profile_entry = profile_config(&helper, Some(&home.path().join("p").join("relay.sock")))
        .entry(Provider::CopilotHarness);
    let mut stale = hosted.entry(Provider::CopilotHarness);
    stale.as_object_mut().unwrap().remove("timeout");
    fs::write(
        &path,
        json!({"mcpServers":{COPILOT_MCP_SERVER: stale, "profile": profile_entry.clone()}})
            .to_string(),
    )
    .unwrap();
    private_fs::set_mode(&path, 0o600).unwrap();
    public.install(&hosted).unwrap();
    let servers = servers_of(&path);
    assert_eq!(
        servers[COPILOT_MCP_SERVER],
        hosted.entry(Provider::CopilotHarness)
    );
    assert_eq!(servers["profile"], profile_entry);
    public.remove(Some(&hosted.endpoint)).unwrap();
    let servers = servers_of(&path);
    assert!(!servers.contains_key(COPILOT_MCP_SERVER));
    assert_eq!(servers["profile"], profile_entry);
}

/// A site profile build released before profile builds named their socket
/// wrote its helper entry with none. After the upgrade the same build, whose
/// helper is exactly that entry's command, rewrites it with `--socket`,
/// removes it, and rolls a failed setup back to it.
#[test]
fn a_profile_build_adopts_its_own_entry_written_before_it_named_its_socket() {
    let home = tempfile::tempdir().unwrap();
    let helper = home
        .path()
        .join("Acme Relay.app/Contents/Helpers/Acme Relay Helper");
    fs::create_dir_all(helper.parent().unwrap()).unwrap();
    fs::write(&helper, "profile helper").unwrap();
    let socket = home.path().join("acme").join("relay.sock");
    let path = home.path().join("mcp-config.json");
    let profile = ProviderFile::new(Provider::CopilotHarness, path.clone())
        .with_copilot_helper(helper.clone())
        .with_copilot_socket(Some(socket.clone()));
    let hosted = profile_config(&helper, Some(&socket));
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "synthetic-workspace".into(),
        account_id: "synthetic-user".into(),
    };
    for dev in [false, true] {
        let mut old = profile_config(&helper, None).entry(Provider::CopilotHarness);
        old["args"] = json!(crate::copilot_dispatch::peer::arguments(&binding, dev, None).unwrap());
        let original = serde_json::to_string_pretty(&json!({"mcpServers":{
            COPILOT_MCP_SERVER: old.clone(),
            "other": {"command": "other"}}}))
        .unwrap();
        fs::write(&path, &original).unwrap();
        private_fs::set_mode(&path, 0o600).unwrap();
        let inspection = profile.inspect(Some(&hosted)).unwrap();
        assert!(inspection.present && !inspection.configured, "dev {dev}");

        let backup = profile.copilot_backup(&hosted).unwrap();
        profile.install(&hosted).unwrap();
        let servers = servers_of(&path);
        assert_eq!(
            servers[COPILOT_MCP_SERVER],
            hosted.entry(Provider::CopilotHarness),
            "dev {dev}"
        );
        assert!(
            servers[COPILOT_MCP_SERVER]["args"]
                .as_array()
                .unwrap()
                .contains(&json!(socket.to_str().unwrap())),
            "dev {dev}"
        );
        assert_eq!(servers["other"], json!({"command": "other"}), "dev {dev}");
        assert!(
            profile.inspect(Some(&hosted)).unwrap().configured,
            "dev {dev}"
        );
        backup.restore(&hosted).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original, "dev {dev}");

        profile.remove(None).unwrap();
        let servers = servers_of(&path);
        assert!(!servers.contains_key(COPILOT_MCP_SERVER), "dev {dev}");
        assert_eq!(servers["other"], json!({"command": "other"}), "dev {dev}");
    }
}

/// A profile build never adopts a no-socket entry it cannot tell from the
/// public app's: one at a public helper path (a profile build named "Agent
/// Relay" has its Mac helper there), or one naming another build's helper.
#[test]
fn a_profile_build_never_adopts_a_no_socket_entry_at_a_public_helper_path() {
    let home = tempfile::tempdir().unwrap();
    let public = home
        .path()
        .join("Agent Relay.app/Contents/Helpers/Agent Relay Helper");
    fs::create_dir_all(public.parent().unwrap()).unwrap();
    fs::write(&public, "public helper").unwrap();
    let own = home.path().join("Acme Relay Helper");
    fs::write(&own, "profile helper").unwrap();
    let socket = home.path().join("acme").join("relay.sock");
    let path = home.path().join("mcp-config.json");
    for (current, entry_helper, label) in [
        (&public, &public, "profile helper at the public app's path"),
        (&own, &public, "the public app's helper"),
    ] {
        let profile = ProviderFile::new(Provider::CopilotHarness, path.clone())
            .with_copilot_helper(current.clone())
            .with_copilot_socket(Some(socket.clone()));
        let hosted = profile_config(current, Some(&socket));
        let public_entry = profile_config(entry_helper, None).entry(Provider::CopilotHarness);
        let original = serde_json::to_string_pretty(&json!({"mcpServers":{
            COPILOT_MCP_SERVER: public_entry}}))
        .unwrap();
        fs::write(&path, &original).unwrap();
        private_fs::set_mode(&path, 0o600).unwrap();
        let inspection = profile.inspect(Some(&hosted)).unwrap();
        assert!(!inspection.present && !inspection.configured, "{label}");
        assert!(profile.install(&hosted).is_err(), "{label}");
        profile.remove(Some(&hosted.endpoint)).unwrap();
        profile.remove(None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original, "{label}");
    }
}
