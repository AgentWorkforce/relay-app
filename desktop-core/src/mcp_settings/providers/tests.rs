use super::*;

fn hosted() -> HostedConfig {
    HostedConfig {
        bearer_token_file: None,
        copilot_stdio: None,
        cursor_stdio: None,
        antigravity_stdio: None,
        opencode_stdio: None,
        endpoint: "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions".into(),
        headers: BTreeMap::from([("Authorization".into(), "Bearer fixture-grant".into())]),
    }
}

#[test]
fn antigravity_repairs_empty_config_without_exposing_its_grant() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(".gemini/config/mcp_config.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();
    let file = ProviderFile::new(Provider::Antigravity, path.clone());
    let mut config = hosted();
    config.antigravity_stdio = Some(CopilotStdio {
        command: root
            .path()
            .join(".local")
            .join("bin")
            .join(if cfg!(windows) {
                "agent-relay-probe.exe"
            } else {
                "agent-relay-probe"
            }),
        args: vec![
            "antigravity-mcp".into(),
            "--site".into(),
            "https://agentrelay.com".into(),
            "--workspace".into(),
            "w".into(),
            "--account".into(),
            "a".into(),
        ],
    });
    file.install(&config).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(!written.contains("fixture-grant"));
    let installed: Value = serde_json::from_str(&written).unwrap();
    assert_eq!(
        installed["mcpServers"][NAME]["tools"]["join_relay"]["eager"],
        true
    );
    assert!(file.inspect(Some(&config)).unwrap().configured);
    let mut legacy = installed;
    legacy["mcpServers"][NAME]
        .as_object_mut()
        .unwrap()
        .remove("tools");
    fs::write(&path, legacy.to_string()).unwrap();
    assert!(!file.inspect(Some(&config)).unwrap().configured);
    file.install(&config).unwrap();
    assert!(file.inspect(Some(&config)).unwrap().configured);
    let mut rotated = config.clone();
    rotated
        .headers
        .insert("Authorization".into(), "Bearer rotated-grant".into());
    assert!(file.inspect(Some(&rotated)).unwrap().configured);
    file.remove(Some(&config.endpoint)).unwrap();
    assert!(!file.inspect(None).unwrap().present);
}

#[test]
fn native_adapters_install_rotate_and_remove_without_changing_other_servers() {
    for (provider, original) in [
        (
            Provider::Cursor,
            "{ // keep\n mcpServers: {other:{command:'other'}}}",
        ),
        (
            Provider::CopilotHarness,
            "{ // keep\n mcpServers: {other:{command:'other'}}, flag:true}",
        ),
        (
            Provider::Copilot,
            "{ // keep\n servers: {other:{command:'other'}}, inputs:[]}",
        ),
        (
            Provider::Grok,
            "# keep\nmodel = 'test'\n[mcp_servers.other]\ncommand = 'other'\n",
        ),
        (
            Provider::OpenCodeV1,
            "{ // keep\n model: 'test', mcp: {other:{type:'local',command:['other']}}}",
        ),
        (
            Provider::OpenCodeV2,
            "{ // keep\n model: 'test', mcp: {servers:{other:{type:'local',command:['other']}}}}",
        ),
        (
            Provider::Devin,
            "{ // keep\n model: 'test', mcpServers: {other:{command:'other'}}}",
        ),
        (
            Provider::Muse,
            "{ // keep\n schema_version:1,model:'test',mcpServers:{other:{command:'other'}}}",
        ),
        (
            Provider::OpenClaw,
            "{ // keep\n model:'test',mcp:{servers:{other:{command:'other'}}}}",
        ),
        (
            Provider::Hermes,
            "# keep\nmodel: test\nmcp_servers:\n  other:\n    command: other\n",
        ),
        (
            Provider::Droid,
            "{ // keep\n mcpServers: {other:{type:'stdio',command:'other',args:[],env:{},disabled:true}}}",
        ),
        (
            Provider::Copilot,
            "{ // keep\n inputs: [], servers: {other:{type:'stdio',command:'other'}}}",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config"));
        fs::write(&file.path, original).unwrap();
        let config = hosted();
        file.install(&config)
            .unwrap_or_else(|e| panic!("{provider:?}: {e}"));
        assert!(
            file.inspect(Some(&config)).unwrap().configured,
            "{provider:?}"
        );
        let installed = fs::read_to_string(&file.path).unwrap();
        assert!(installed.contains("keep"), "{provider:?}");
        assert!(file.servers(&installed).unwrap().contains_key("other"));
        file.install(&config).unwrap();
        assert_eq!(installed, fs::read_to_string(&file.path).unwrap());
        let mut rotated = config.clone();
        rotated
            .headers
            .insert("Authorization".into(), "Bearer replacement-fixture".into());
        file.install(&rotated).unwrap();
        assert!(!file.inspect(Some(&config)).unwrap().configured);
        file.remove(Some(&config.endpoint)).unwrap();
        assert!(!file.inspect(None).unwrap().present);
        assert!(file
            .servers(&file.read().unwrap())
            .unwrap()
            .contains_key("other"));
    }
}

#[test]
fn empty_configs_install_and_muse_keeps_legacy_schema_unambiguous() {
    for provider in [
        Provider::Cursor,
        Provider::CopilotHarness,
        Provider::Copilot,
        Provider::Grok,
        Provider::OpenCodeV1,
        Provider::OpenCodeV2,
        Provider::Devin,
        Provider::Muse,
        Provider::OpenClaw,
        Provider::Hermes,
        Provider::Droid,
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("sub/config"));
        file.install(&hosted())
            .unwrap_or_else(|e| panic!("{provider:?}: {e}"));
        assert!(file.inspect(Some(&hosted())).unwrap().configured);
    }
    let root = tempfile::tempdir().unwrap();
    let file = ProviderFile::new(Provider::Muse, root.path().join("settings.json"));
    fs::write(
        &file.path,
        r#"{"schema_version":1,"mcp_servers":{"other":{"transport":"stdio","command":"other"}}}"#,
    )
    .unwrap();
    file.install(&hosted()).unwrap();
    assert!(file.inspect(Some(&hosted())).unwrap().configured);
    let actual: Value = serde_json::from_str(&file.read().unwrap()).unwrap();
    assert!(actual.get("mcpServers").is_none());
    assert_eq!(actual["mcp_servers"][NAME]["transport"], "streamable_http");
}

#[test]
fn malformed_and_unrelated_named_servers_fail_closed() {
    for (provider, original) in [
        (Provider::Grok, "invalid ["),
        (Provider::Hermes, "mcp_servers: ["),
        (Provider::Devin, "{broken"),
        (Provider::Muse, r#"{"mcpServers":{},"mcp_servers":{}}"#),
        (
            Provider::OpenClaw,
            r#"{"mcp":{"servers":{"agent-relay":{"url":"https://other.example/mcp"}}}}"#,
        ),
        (Provider::Devin, r#"{"mcpServers":{},"mcpServers":{}}"#),
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config"));
        fs::write(&file.path, original).unwrap();
        assert!(file.install(&hosted()).is_err(), "{provider:?}");
        assert_eq!(fs::read_to_string(&file.path).unwrap(), original);
    }
}

#[test]
fn recognized_aliases_are_replaced_but_custom_entries_survive_uninstall() {
    let root = tempfile::tempdir().unwrap();
    let file = ProviderFile::new(Provider::Devin, root.path().join("config.json"));
    fs::write(&file.path,r#"{"mcpServers":{"old":{"command":"npx","args":["-y","agent-relay","mcp"]},"other":{"command":"unrelated-agent-relay"}}}"#).unwrap();
    file.install(&hosted()).unwrap();
    assert!(!file
        .servers(&file.read().unwrap())
        .unwrap()
        .contains_key("old"));
    fs::write(
        &file.path,
        r#"{"mcpServers":{"agent-relay":{"url":"https://custom.example/mcp"}}}"#,
    )
    .unwrap();
    let original = file.read().unwrap();
    file.remove(Some(&hosted().endpoint)).unwrap();
    assert_eq!(file.read().unwrap(), original);
}

#[test]
fn path_resolution_uses_only_supplied_environment() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("dev-clients");
    let env = BTreeMap::from([
        ("GROK_HOME", "~/custom-grok"),
        ("XDG_CONFIG_HOME", "~/config"),
        ("OPENCLAW_CONFIG_PATH", "~/claw/settings.json"),
    ]);
    let paths = Locations::from_env(&home, &|key| env.get(key).map(|value| value.to_string()));
    assert_eq!(paths.grok, home.join("custom-grok/config.toml"));
    assert_eq!(paths.muse, home.join("config/muse/settings.json"));
    assert_eq!(paths.openclaw, home.join("claw/settings.json"));
    assert!(paths.opencode.iter().all(|path| path.starts_with(&home)));
}

#[cfg(unix)]
#[test]
fn credential_files_are_private_and_symlink_targets_are_never_changed() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    fs::write(&target, "{}").unwrap();
    let file = ProviderFile::new(Provider::Devin, root.path().join("config"));
    symlink(&target, &file.path).unwrap();
    assert!(file.install(&hosted()).is_err());
    assert_eq!(fs::read_to_string(target).unwrap(), "{}");
    fs::remove_file(&file.path).unwrap();
    file.install(&hosted()).unwrap();
    assert_eq!(
        fs::metadata(&file.path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn signed_out_uninstall_recognizes_owned_development_endpoints() {
    let mut config = hosted();
    config.endpoint = "http://127.0.0.1:3100/cloud/api/v1/mcp/shared-sessions".into();
    for provider in [
        Provider::Grok,
        Provider::Devin,
        Provider::Hermes,
        Provider::Droid,
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config"));
        file.install(&config).unwrap();
        assert!(file.inspect(None).unwrap().present);
        file.remove(None).unwrap();
        assert!(!file.inspect(None).unwrap().present);
    }
}

#[cfg(unix)]
#[test]
fn parent_symlinks_are_rejected_and_readable_credentials_are_repaired() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), root.path().join("profile")).unwrap();
    let symlinked = ProviderFile::new(Provider::Devin, root.path().join("profile/config.json"));
    assert!(symlinked.install(&hosted()).is_err());
    assert!(!outside.path().join("config.json").exists());
    let file = ProviderFile::new(Provider::Devin, root.path().join("config.json"));
    file.install(&hosted()).unwrap();
    private_fs::set_mode(&file.path, 0o644).unwrap();
    assert!(!file.inspect(Some(&hosted())).unwrap().configured);
    file.install(&hosted()).unwrap();
    assert!(file.inspect(Some(&hosted())).unwrap().configured);
}

#[test]
fn inline_toml_and_yaml_maps_accept_native_installation() {
    for (provider, original) in [
        (
            Provider::Grok,
            "mcp_servers = {other = {command = 'other'}}\n",
        ),
        (
            Provider::Hermes,
            "{model: test, mcp_servers: {other: {command: other}}}\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config"));
        fs::write(&file.path, original).unwrap();
        file.install(&hosted()).unwrap();
        assert!(file.inspect(Some(&hosted())).unwrap().configured);
        assert!(file
            .servers(&file.read().unwrap())
            .unwrap()
            .contains_key("other"));
    }
}

#[test]
fn openclaw_home_is_a_home_override_and_explicit_config_has_highest_precedence() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let mut env = BTreeMap::from([
        (
            "OPENCLAW_HOME",
            root.path().join("alternate").to_string_lossy().into_owned(),
        ),
        ("OPENCLAW_PROFILE", "work".into()),
    ]);
    let resolve = |env: &BTreeMap<&str, String>| {
        Locations::from_env(&home, &|key| env.get(key).cloned()).openclaw
    };
    assert_eq!(
        resolve(&env),
        root.path().join("alternate/.openclaw-work/openclaw.json")
    );
    env.insert(
        "OPENCLAW_STATE_DIR",
        root.path().join("state").to_string_lossy().into_owned(),
    );
    assert_eq!(resolve(&env), root.path().join("state/openclaw.json"));
    env.insert(
        "OPENCLAW_CONFIG_PATH",
        root.path()
            .join("explicit.json")
            .to_string_lossy()
            .into_owned(),
    );
    assert_eq!(resolve(&env), root.path().join("explicit.json"));
}

#[test]
fn copilot_writes_an_http_server_under_vscode_servers() {
    let root = tempfile::tempdir().unwrap();
    let file = ProviderFile::new(Provider::Copilot, root.path().join("mcp.json"));
    let config = hosted();
    file.install(&config).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    let entry = &written["servers"][COPILOT_HISTORY_MCP_SERVER];
    assert_eq!(entry["type"], "http");
    assert_eq!(entry["url"], config.endpoint);
    assert_eq!(entry["headers"]["Authorization"], "Bearer fixture-grant");
    assert!(written.get("mcpServers").is_none());
}

#[test]
fn copilot_config_lives_in_the_vscode_user_directory() {
    let home = Path::new(if cfg!(windows) {
        "C:\\Users\\person"
    } else {
        "/home/person"
    });
    let copilot = Locations::from_env(home, &|_| None).copilot;
    #[cfg(windows)]
    assert_eq!(
        copilot,
        home.join("AppData/Roaming")
            .join("Code")
            .join("User")
            .join("mcp.json")
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        copilot,
        home.join("Library/Application Support/Code/User/mcp.json")
    );
    #[cfg(not(any(windows, target_os = "macos")))]
    assert_eq!(copilot, home.join(".config/Code/User/mcp.json"));
    let custom = if cfg!(windows) {
        "C:\\Profiles\\Roaming"
    } else {
        "/profiles/config"
    };
    let explicit = Locations::from_env(home, &|key| {
        matches!(key, "APPDATA" | "XDG_CONFIG_HOME").then(|| custom.to_string())
    })
    .copilot;
    if cfg!(target_os = "macos") {
        assert_eq!(explicit, copilot);
    } else {
        assert_eq!(
            explicit,
            Path::new(custom).join("Code").join("User").join("mcp.json")
        );
    }
}

#[test]
fn copilot_owned_legacy_names_migrate_and_foreign_names_are_preserved() {
    for (provider, command) in [
        (Provider::CopilotHarness, None),
        (Provider::Copilot, None),
        (
            Provider::Copilot,
            Some(json!({"command":"npx","args":["-y","agent-relay","mcp"]})),
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config.json"));
        let config = hosted();
        let mut legacy = Map::new();
        legacy.insert(
            NAME.into(),
            command.unwrap_or_else(|| config.entry(provider)),
        );
        legacy.insert("unrelated".into(), json!({"command":"custom"}));
        let key = if provider == Provider::Copilot {
            "servers"
        } else {
            "mcpServers"
        };
        fs::write(&file.path, json!({key:legacy}).to_string()).unwrap();
        assert!(file.inspect(Some(&config)).unwrap().present);
        assert!(!file.inspect(Some(&config)).unwrap().configured);
        file.install(&config).unwrap();
        let written = file.servers(&file.read().unwrap()).unwrap();
        assert_eq!(
            written.get(provider.server_name()),
            Some(&config.entry(provider))
        );
        assert!(!written.contains_key(NAME));
        assert_eq!(written["unrelated"]["command"], "custom");
        file.remove(Some(&config.endpoint)).unwrap();
        assert!(!file.inspect(None).unwrap().present);
        let removed = file.servers(&file.read().unwrap()).unwrap();
        assert!(!removed.contains_key(provider.server_name()));
        assert!(!removed.contains_key(NAME));
        fs::write(
            &file.path,
            json!({key:{NAME:{"command":"custom"}}}).to_string(),
        )
        .unwrap();
        file.install(&config).unwrap();
        assert_eq!(
            file.servers(&file.read().unwrap()).unwrap()[NAME]["command"],
            "custom"
        );
        file.remove(Some(&config.endpoint)).unwrap();
        assert_eq!(
            file.servers(&file.read().unwrap()).unwrap()[NAME]["command"],
            "custom"
        );
    }
}
#[test]
fn copilot_foreign_canonical_name_blocks_legacy_migration_without_mutation() {
    for provider in [Provider::CopilotHarness, Provider::Copilot] {
        let root = tempfile::tempdir().unwrap();
        let file = ProviderFile::new(provider, root.path().join("config.json"));
        let config = hosted();
        let key = if provider == Provider::Copilot {
            "servers"
        } else {
            "mcpServers"
        };
        let original =
            json!({key:{NAME:config.entry(provider),(provider.server_name()):{"command":"custom"}}})
                .to_string();
        fs::write(&file.path, &original).unwrap();
        assert!(file.install(&config).is_err());
        assert_eq!(file.read().unwrap(), original);
    }
}

#[test]
fn droid_writes_an_http_server_and_keeps_other_servers_and_their_keys() {
    let root = tempfile::tempdir().unwrap();
    let file = ProviderFile::new(Provider::Droid, root.path().join(".factory/mcp.json"));
    let other = json!({
        "type": "stdio",
        "command": "other",
        "args": ["--flag"],
        "env": {"KEY": "value"},
        "disabled": true,
    });
    fs::create_dir_all(file.path.parent().unwrap()).unwrap();
    fs::write(
        &file.path,
        json!({"mcpServers": {"other": other}, "theme": "dark"}).to_string(),
    )
    .unwrap();
    let config = hosted();
    file.install(&config).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    let entry = &written["mcpServers"][NAME];
    assert_eq!(entry["type"], "http");
    assert_eq!(entry["url"], config.endpoint);
    assert_eq!(entry["headers"]["Authorization"], "Bearer fixture-grant");
    assert_eq!(written["mcpServers"]["other"], other);
    assert_eq!(written["theme"], "dark");
    file.remove(Some(&config.endpoint)).unwrap();
    let removed: Value = serde_json::from_str(&fs::read_to_string(&file.path).unwrap()).unwrap();
    assert!(removed["mcpServers"].get(NAME).is_none());
    assert_eq!(removed["mcpServers"]["other"], other);
    assert_eq!(removed["theme"], "dark");
}

#[test]
fn droid_config_lives_in_factory_home_and_follows_the_override() {
    let home = Path::new(if cfg!(windows) {
        "C:\\Users\\person"
    } else {
        "/home/person"
    });
    let resolve = |value: Option<&str>| {
        Locations::from_env(home, &|key| {
            (key == "FACTORY_HOME_OVERRIDE")
                .then(|| value.map(str::to_string))
                .flatten()
        })
        .droid
    };
    // Windows has no separate default: `%USERPROFILE%\.factory`, which is the
    // home the app already resolves.
    let default = home.join(".factory").join("mcp.json");
    assert_eq!(resolve(None), default);
    assert_eq!(resolve(Some("  ")), default);
    assert_eq!(resolve(Some("relative/factory")), default);
    let custom = if cfg!(windows) {
        "C:\\Factory"
    } else {
        "/srv/factory"
    };
    assert_eq!(
        resolve(Some(custom)),
        Path::new(custom).join(".factory").join("mcp.json")
    );
    assert_eq!(
        resolve(Some("~/alternate")),
        home.join("alternate").join(".factory").join("mcp.json")
    );
    assert_eq!(resolve(Some("~")), default);
}

fn opencode_transport(root: &Path) -> CopilotStdio {
    let command = root.join(".local/bin/agent-relay-probe");
    fs::create_dir_all(command.parent().unwrap()).unwrap();
    fs::write(&command, "").unwrap();
    CopilotStdio {
        command,
        args: crate::opencode_dispatch::arguments(
            &super::super::Binding {
                site_url: "https://agentrelay.com".into(),
                workspace_id: "w".into(),
                account_id: "a".into(),
            },
            false,
            None,
        ),
    }
}

#[test]
fn opencode_1_runs_the_attested_helper_without_its_grant_and_2_stays_remote() {
    let root = tempfile::tempdir().unwrap();
    let mut config = hosted();
    config.opencode_stdio = Some(opencode_transport(root.path()));
    let v1 = ProviderFile::new(Provider::OpenCodeV1, root.path().join("opencode.jsonc"));
    fs::write(
        &v1.path,
        "{ // keep\n mcp: {other:{type:'local',command:['other']}}}",
    )
    .unwrap();
    v1.install(&config).unwrap();
    assert!(v1.inspect(Some(&config)).unwrap().configured);
    let installed = fs::read_to_string(&v1.path).unwrap();
    assert!(installed.contains("keep") && installed.contains("other"));
    assert!(
        !installed.contains("fixture-grant"),
        "no grant in OpenCode's file"
    );
    let entry = &v1.servers(&installed).unwrap()[NAME];
    assert_eq!(entry["type"], "local");
    assert_eq!(entry["enabled"], true);
    assert_eq!(entry["timeout"], copilot::OPENCODE_TIMEOUT_MS);
    let command = entry["command"].as_array().unwrap();
    assert_eq!(command[1], crate::opencode_dispatch::SUBCOMMAND);
    assert!(copilot::managed_opencode_stdio(
        entry,
        Some(&config.endpoint),
        None
    ));
    // A remote entry an older build wrote is replaced, and removal leaves
    // other servers.
    let old = ProviderFile::new(Provider::OpenCodeV1, root.path().join("old.json"));
    old.install(&hosted()).unwrap();
    old.install(&config).unwrap();
    assert!(old.inspect(Some(&config)).unwrap().configured);
    assert!(!fs::read_to_string(&old.path)
        .unwrap()
        .contains("fixture-grant"));
    v1.remove(Some(&config.endpoint)).unwrap();
    assert!(!v1.inspect(None).unwrap().present);
    assert!(v1
        .servers(&v1.read().unwrap())
        .unwrap()
        .contains_key("other"));
    // OpenCode 2.x names its chat itself and keeps the remote entry.
    let v2 = ProviderFile::new(Provider::OpenCodeV2, root.path().join("v2.json"));
    v2.install(&config).unwrap();
    let entry = &v2.servers(&v2.read().unwrap()).unwrap()[NAME];
    assert_eq!(entry["type"], "remote");
}

/// A person's servers in both of OpenCode's places, in shapes Agent Relay
/// must never rewrite: OpenCode 1's camelCase OAuth, integer and float
/// timeouts, `cwd`, an `{enabled}` override, servers named `timeout` and
/// `servers`, and OpenCode 2's snake_case OAuth, timeout object, `cwd`,
/// `codemode` and its `mcp.timeout` defaults.
const OPENCODE_MIXED: &str = r#"{ // keep top
  "model": "x",
  "mcp": {
    // keep in mcp
    "oauth1": {"type": "remote", "url": "https://o.example/mcp", "oauth": {"clientId": "c", "callbackPort": 1234}},
    "slow": {"type": "local", "command": ["/usr/bin/true"], "timeout": 9000, "cwd": "/tmp"},
    "floaty": {"type": "local", "command": ["/usr/bin/false"], "timeout": 9000.0},
    "off": {"enabled": false},
    "timeout": {"type": "local", "command": ["/usr/bin/env"]},
    "servers2": {"type": "remote", "url": "https://n.example/mcp", "enabled": true}
  }
}"#;

fn opencode_person_servers(text: &str) -> (Map<String, Value>, Option<Value>) {
    let value: Value = json5::from_str(text).unwrap();
    let mut top = value["mcp"].as_object().cloned().unwrap_or_default();
    top.remove(NAME);
    let mut nested = top.remove("servers");
    if let Some(Value::Object(servers)) = nested.as_mut() {
        servers.remove(NAME);
    }
    (top, nested)
}

#[test]
fn opencode_repair_never_rewrites_the_persons_servers_in_either_direction() {
    // Findings 3, 4, 5, 6, 16: no conversion of anyone else's entry.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.jsonc");
    fs::write(&path, OPENCODE_MIXED).unwrap();
    let (top_before, _) = opencode_person_servers(OPENCODE_MIXED);
    let v2 = ProviderFile::new(Provider::OpenCodeV2, path.clone());
    v2.install(&hosted()).unwrap();
    assert!(v2.inspect(Some(&hosted())).unwrap().configured);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("keep top"));
    let (top, nested) = opencode_person_servers(&written);
    assert_eq!(top, top_before, "OpenCode 1 servers stay as written");
    assert_eq!(
        nested,
        Some(json!({})),
        "only Agent Relay's entry is under mcp.servers"
    );
    let value: Value = json5::from_str(&written).unwrap();
    assert_eq!(value["mcp"]["servers"][NAME]["type"], "remote");
    // And back to OpenCode 1: Agent Relay's OpenCode 2 entry leaves
    // mcp.servers, the emptied container goes, the person's are untouched.
    let v1 = ProviderFile::new(Provider::OpenCodeV1, path.clone());
    v1.install(&hosted()).unwrap();
    assert!(v1.inspect(Some(&hosted())).unwrap().configured);
    let written = fs::read_to_string(&path).unwrap();
    let (top, nested) = opencode_person_servers(&written);
    assert_eq!(top, top_before);
    assert_eq!(nested, None);
    // A person's OpenCode 2 servers stay under mcp.servers for OpenCode 1
    // (which reads them there too), with OpenCode 2's words and defaults.
    let v2_text = r#"{"mcp":{"timeout":{"startup":1000},"servers":{"t":{"type":"local","command":["t"],"disabled":false,"timeout":{"catalog":4000},"cwd":"/tmp","codemode":true},"o":{"type":"remote","url":"https://o.example/mcp","oauth":{"client_id":"c","auth_server_metadata_url":"https://o.example/m"}}}}}"#;
    fs::write(&path, v2_text).unwrap();
    v1.install(&hosted()).unwrap();
    let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let before: Value = serde_json::from_str(v2_text).unwrap();
    assert_eq!(value["mcp"]["servers"], before["mcp"]["servers"]);
    assert_eq!(value["mcp"]["timeout"], before["mcp"]["timeout"]);
    assert_eq!(value["mcp"][NAME]["enabled"], true);
    assert!(v1.inspect(Some(&hosted())).unwrap().configured);
}

#[test]
fn opencode_2_repair_replaces_the_installed_opencode_1_helper_and_removal_removes_it() {
    // Finding 1 (BLOCKER): the app's own OpenCode 1 helper directly under
    // `mcp` is recognized as Agent Relay's by the OpenCode 2 adapter.
    let root = tempfile::tempdir().unwrap();
    let transport = opencode_transport(root.path());
    let mut config = hosted();
    config.opencode_stdio = Some(transport.clone());
    let path = root.path().join("opencode.json");
    let v1 = ProviderFile::new(Provider::OpenCodeV1, path.clone())
        .with_copilot_helper(transport.command.clone());
    fs::write(
        &path,
        r#"{"mcp":{"other":{"type":"local","command":["o"]}}}"#,
    )
    .unwrap();
    v1.install(&config).unwrap();
    assert!(v1.inspect(Some(&config)).unwrap().configured);
    let v2 = ProviderFile::new(Provider::OpenCodeV2, path.clone())
        .with_copilot_helper(transport.command.clone());
    // Before repair the leftover helper counts as present, not configured.
    let before = v2.inspect(Some(&config)).unwrap();
    assert!(before.present && !before.configured);
    v2.install(&config).unwrap();
    assert!(v2.inspect(Some(&config)).unwrap().configured);
    let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!(
        value["mcp"].get(NAME).is_none(),
        "the OpenCode 1 helper is gone"
    );
    assert_eq!(value["mcp"]["servers"][NAME]["type"], "remote");
    assert_eq!(
        value["mcp"]["other"],
        json!({"type":"local","command":["o"]})
    );
    // Removal takes Agent Relay out of both places, and reports truthfully.
    fs::write(
        &path,
        serde_json::to_string(&json!({"mcp":{NAME: config.entry(Provider::OpenCodeV1),
            "servers":{NAME: config.entry(Provider::OpenCodeV2)}}}))
        .unwrap(),
    )
    .unwrap();
    v2.remove(Some(&config.endpoint)).unwrap();
    assert!(!v2.inspect(None).unwrap().present);
    let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!(value["mcp"].get(NAME).is_none());
    assert!(value["mcp"]["servers"].get(NAME).is_none());
    // An unreleased build's OpenCode 2 wording of the helper is also ours.
    let mut worded = config.entry(Provider::OpenCodeV1);
    worded.as_object_mut().unwrap().remove("enabled");
    worded["disabled"] = json!(false);
    worded["timeout"] = json!({"execution": copilot::OPENCODE_TIMEOUT_MS});
    assert!(copilot::managed_opencode_stdio(
        &worded,
        None,
        Some(&transport.command)
    ));
}

#[test]
fn opencode_servers_named_timeout_or_servers_are_servers() {
    // Finding 2: decided by shape, not by name, in both adapters.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.json");
    let text = r#"{"mcp":{"timeout":{"type":"local","command":["t"]},"servers":{"type":"remote","url":"https://s.example/mcp"}}}"#;
    fs::write(&path, text).unwrap();
    let v1 = ProviderFile::new(Provider::OpenCodeV1, path.clone());
    let servers = v1.servers(text).unwrap();
    assert!(servers.contains_key("timeout") && servers.contains_key("servers"));
    v1.install(&hosted()).unwrap();
    let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        value["mcp"]["timeout"],
        json!({"type":"local","command":["t"]})
    );
    assert_eq!(
        value["mcp"]["servers"],
        json!({"type":"remote","url":"https://s.example/mcp"})
    );
    assert!(!opencode_2_layout(text));
    // OpenCode 2 cannot add its list over a server named `servers`.
    fs::write(&path, text).unwrap();
    let v2 = ProviderFile::new(Provider::OpenCodeV2, path.clone());
    assert!(v2.install(&hosted()).unwrap_err().contains("named servers"));
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    // OpenCode 2's `timeout` defaults are not a server for OpenCode 1.
    let defaults = r#"{"mcp":{"timeout":{"execution":7000}}}"#;
    fs::write(&path, defaults).unwrap();
    assert!(v1.servers(defaults).unwrap().is_empty());
    v1.install(&hosted()).unwrap();
    let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(value["mcp"]["timeout"], json!({"execution":7000}));
}

#[test]
fn opencode_files_without_agent_relay_are_left_byte_for_byte() {
    // Findings 7-11: no migration, so no backup and no edit of a file with
    // no Agent Relay entry.
    let root = tempfile::tempdir().unwrap();
    for (provider, name) in [
        (Provider::OpenCodeV1, "a.jsonc"),
        (Provider::OpenCodeV2, "b.jsonc"),
    ] {
        let path = root.path().join(name);
        fs::write(&path, OPENCODE_MIXED).unwrap();
        ProviderFile::new(provider, path.clone())
            .remove(None)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), OPENCODE_MIXED);
        ProviderFile::new(provider, path.clone())
            .install(&hosted())
            .unwrap();
    }
    let leftovers: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains("backup"))
        .collect();
    assert!(leftovers.is_empty(), "no backup files: {leftovers:?}");
}

#[test]
fn opencode_inspection_judges_where_agent_relay_actually_is() {
    // Finding 12: an entry left in the other version's place is present but
    // not configured; a skipped write is reported.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.json");
    let text = serde_json::to_string(
        &json!({"mcp":{"servers":{NAME: hosted().entry(Provider::OpenCodeV2)}}}),
    )
    .unwrap();
    fs::write(&path, &text).unwrap();
    private_fs::set_mode(&path, 0o600).unwrap();
    let v1 = ProviderFile::new(Provider::OpenCodeV1, path.clone());
    let inspection = v1.inspect(Some(&hosted())).unwrap();
    assert!(inspection.present && !inspection.configured);
    assert!(!files::update_checked(&path, |_| None).unwrap());
    assert!(
        !files::update_checked(&path, |current| (current == "stale").then(String::new)).unwrap()
    );
    assert!(files::update_checked(&path, |current| Some(current.to_string())).unwrap());
}

#[test]
fn opencode_layout_without_a_version_sees_opencode_2_defaults() {
    // Finding 13.
    assert!(opencode_2_layout(
        r#"{"mcp":{"timeout":{"execution":7000}}}"#
    ));
    assert!(opencode_2_layout(r#"{"mcp":{"servers":{}}}"#));
    assert!(!opencode_2_layout(
        r#"{"mcp":{"a":{"type":"local","command":["a"]}}}"#
    ));
    assert!(!opencode_2_layout("{}"));
}

#[test]
fn other_providers_ignore_an_unrelated_top_level_mcp() {
    // Finding 14.
    let root = tempfile::tempdir().unwrap();
    for provider in [Provider::Cursor, Provider::Droid] {
        let path = root.path().join(format!("{provider:?}.json"));
        fs::write(&path, r#"{"mcp": null, "mcpServers": {}}"#).unwrap();
        let file = ProviderFile::new(provider, path.clone());
        file.install(&hosted()).unwrap();
        assert!(file.inspect(Some(&hosted())).unwrap().configured);
        let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["mcp"], Value::Null);
    }
}

#[test]
fn opencode_2_keeps_comments_outside_its_servers_list() {
    // Finding 15: only `mcp.servers` is rewritten when only it changes.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.jsonc");
    let text = "{\n mcp: {\n  // keep beside servers\n  timeout: {execution: 7000}, // keep after timeout\n  servers: {},\n },\n}";
    fs::write(&path, text).unwrap();
    ProviderFile::new(Provider::OpenCodeV2, path.clone())
        .install(&hosted())
        .unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("keep beside servers") && written.contains("keep after timeout"));
}

#[test]
fn a_foreign_agent_relay_server_in_either_opencode_place_blocks_installation() {
    // Finding 16: the two versions resolve a name in both places oppositely.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.json");
    let foreign = json!({"type":"local","command":["someone-else"]});
    for (provider, text) in [
        (
            Provider::OpenCodeV1,
            json!({"mcp":{"servers":{NAME: foreign.clone()}}}),
        ),
        (Provider::OpenCodeV2, json!({"mcp":{NAME: foreign.clone()}})),
    ] {
        let text = serde_json::to_string(&text).unwrap();
        fs::write(&path, &text).unwrap();
        let error = ProviderFile::new(provider, path.clone())
            .install(&hosted())
            .unwrap_err();
        assert!(error.contains("different server"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        // Removal never touches it either.
        ProviderFile::new(provider, path.clone())
            .remove(None)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn a_duplicated_opencode_container_fails_closed() {
    // Finding 18.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.json");
    for text in [
        r#"{"mcp":{"servers":{"a":{"type":"local","command":["1"]}},"servers":{"b":{"type":"local","command":["2"]}}}}"#,
        r#"{"mcp":{},"mcp":{}}"#,
    ] {
        fs::write(&path, text).unwrap();
        for provider in [Provider::OpenCodeV1, Provider::OpenCodeV2] {
            let file = ProviderFile::new(provider, path.clone());
            assert!(file.install(&hosted()).is_err());
            assert!(file.inspect(None).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}

#[test]
fn only_the_exact_opencode_helper_entry_is_agent_relays() {
    let root = tempfile::tempdir().unwrap();
    let transport = opencode_transport(root.path());
    let mut config = hosted();
    config.opencode_stdio = Some(transport.clone());
    let entry = config.entry(Provider::OpenCodeV1);
    let helper = Some(transport.command.as_path());
    assert!(copilot::managed_opencode_stdio(&entry, None, helper));
    let mut extra = entry.clone();
    extra["environment"] = json!({"X": "1"});
    assert!(!copilot::managed_opencode_stdio(&extra, None, helper));
    let mut other = entry.clone();
    other["command"][0] = json!("/usr/local/bin/someone-else");
    assert!(!copilot::managed_opencode_stdio(&other, None, helper));
    let mut flag = entry.clone();
    flag["command"]
        .as_array_mut()
        .unwrap()
        .push(json!("--token"));
    assert!(!copilot::managed_opencode_stdio(&flag, None, helper));
    let mut cursor = entry.clone();
    cursor["command"][1] = json!("cursor-mcp");
    assert!(!copilot::managed_opencode_stdio(&cursor, None, helper));
    assert!(!copilot::managed_opencode_stdio(
        &entry,
        Some("https://elsewhere.example/cloud/api/v1/mcp/shared-sessions"),
        helper
    ));
}

#[test]
fn only_the_helper_timeout_agent_relay_ships_is_agent_relays() {
    // A hand-written copy of the helper with another timeout is a person's,
    // in either OpenCode's words.
    let root = tempfile::tempdir().unwrap();
    let transport = opencode_transport(root.path());
    let mut config = hosted();
    config.opencode_stdio = Some(transport.clone());
    let helper = Some(transport.command.as_path());
    let shipped = config.entry(Provider::OpenCodeV1);
    assert!(copilot::managed_opencode_stdio(&shipped, None, helper));
    let mut longer = shipped.clone();
    longer["timeout"] = json!(120_000);
    assert!(!copilot::managed_opencode_stdio(&longer, None, helper));
    let mut worded = shipped.clone();
    worded.as_object_mut().unwrap().remove("enabled");
    worded["disabled"] = json!(false);
    worded["timeout"] = json!({"execution": copilot::OPENCODE_TIMEOUT_MS});
    assert!(copilot::managed_opencode_stdio(&worded, None, helper));
    worded["timeout"] = json!({"execution": 120_000});
    assert!(!copilot::managed_opencode_stdio(&worded, None, helper));
    // Such an entry blocks installation and survives removal.
    let path = root.path().join("opencode.json");
    let text = serde_json::to_string(&json!({"mcp":{NAME: longer}})).unwrap();
    for provider in [Provider::OpenCodeV1, Provider::OpenCodeV2] {
        fs::write(&path, &text).unwrap();
        let file = ProviderFile::new(provider, path.clone())
            .with_copilot_helper(transport.command.clone());
        assert!(file.install(&config).is_err());
        file.remove(Some(&config.endpoint)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn inspection_reports_a_foreign_agent_relay_name_in_the_other_opencode_place() {
    // Inspection agrees with repair, which refuses this file.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.json");
    let foreign = json!({"type":"local","command":["someone-else"]});
    for (provider, value) in [
        (
            Provider::OpenCodeV2,
            json!({"mcp":{NAME: foreign.clone(), "servers":{NAME: hosted().entry(Provider::OpenCodeV2)}}}),
        ),
        (
            Provider::OpenCodeV1,
            json!({"mcp":{NAME: hosted().entry(Provider::OpenCodeV1), "servers":{NAME: foreign.clone()}}}),
        ),
    ] {
        fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
        private_fs::set_mode(&path, 0o600).unwrap();
        let file = ProviderFile::new(provider, path.clone());
        let inspection = file.inspect(Some(&hosted())).unwrap();
        assert!(inspection.present && !inspection.configured, "{provider:?}");
        assert!(file
            .install(&hosted())
            .unwrap_err()
            .contains("different server"));
    }
}

#[test]
fn a_comment_between_an_unquoted_opencode_key_and_its_colon_is_valid() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("opencode.jsonc");
    for provider in [Provider::OpenCodeV1, Provider::OpenCodeV2] {
        fs::write(
            &path,
            "{mcp/* a */: {servers/* note */: {}, other // why\n: {type:'local', command:['o']}}}",
        )
        .unwrap();
        let file = ProviderFile::new(provider, path.clone());
        file.inspect(None).unwrap();
        file.install(&hosted()).unwrap();
        assert!(
            file.inspect(Some(&hosted())).unwrap().configured,
            "{provider:?}"
        );
        file.remove(None).unwrap();
        let value: Value = json5::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["mcp"]["other"]["command"], json!(["o"]));
    }
    // Duplicates are still found through such comments.
    fs::write(&path, "{mcp: {servers/* a */: {}, servers/* b */: {}}}").unwrap();
    assert!(ProviderFile::new(Provider::OpenCodeV2, path.clone())
        .inspect(None)
        .is_err());
}
