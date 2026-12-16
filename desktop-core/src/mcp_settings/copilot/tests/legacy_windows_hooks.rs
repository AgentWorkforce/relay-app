//! A Windows hook document written by an earlier core (PowerShell `&` form)
//! is migrated to today's `exec` + `args` form by the ordinary refresh that
//! runs at startup and on every rediscover tick. Anything else stays as is.
use super::*;

const EVENTS: [(&str, &str, u64); 4] = [
    ("sessionStart", "start", 20),
    ("preToolUse", "before", 60),
    ("postToolUse", "tool", 10),
    ("agentStop", "stop", 3600),
];

/// The document an earlier core wrote on Windows, reproduced from
/// agent-relay-node 0eb92cc7 `crates/relay-node/src/relay/copilot/settings.rs`:
/// `legacy_windows_value` (lines 166-181) with `legacy_dev = false`, its
/// `hook_command` Windows branch (lines 78-91) and `powershell_quote`
/// (lines 95-109). The core does not expose that builder to embedders.
fn legacy_windows_document(helper: &Path) -> Value {
    let mut quoted = String::from("'");
    for c in helper.to_string_lossy().chars() {
        if ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'].contains(&c) {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    let mut hooks = serde_json::Map::new();
    for (event, flag, timeout) in EVENTS {
        hooks.insert(
            event.into(),
            json!([{
                "type": "command",
                "powershell": format!("& {quoted} copilot-hook --event {flag}"),
                "timeoutSec": timeout,
            }]),
        );
    }
    json!({"version": 1, "agentRelayManagedBy": "agent-relay-desktop", "hooks": hooks})
}

fn select_copilot(app: &Installer, binding: &Binding) {
    app.select(vec!["copilot".into()], Some(binding), None)
        .unwrap();
    app.set_provider_credentials(
        binding,
        BTreeMap::from([("copilot".into(), "copilot-fixture-grant".into())]),
    );
}

fn write_hooks(app: &Installer, value: &Value) -> PathBuf {
    let hooks = app.copilot_config().hooks_file();
    fs::create_dir_all(hooks.parent().unwrap()).unwrap();
    fs::write(&hooks, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    hooks
}

fn copilot_state(app: &Installer, binding: &Binding) -> String {
    app.report(Some(binding), Some("ready".into()))
        .tools
        .into_iter()
        .find(|row| row.id == "copilot")
        .unwrap()
        .state
}

#[test]
fn refresh_migrates_an_owned_legacy_powershell_hook_document_to_exec_args() {
    let home = tempfile::tempdir().unwrap();
    let (app, binding) = fixture(home.path()).unwrap();
    select_copilot(&app, &binding);
    let helper = app.copilot_helper();
    let hooks = write_hooks(&app, &legacy_windows_document(&helper));
    assert!(
        !app.copilot_settings().enabled(),
        "the legacy document is owned but not an installed hook until rewritten"
    );

    assert!(app.refresh(Some(&binding)).is_empty());

    let value: Value = serde_json::from_slice(&fs::read(&hooks).unwrap()).unwrap();
    assert_eq!(value["version"], 1);
    assert_eq!(value["agentRelayManagedBy"], "agent-relay-desktop");
    assert_eq!(value["hooks"].as_object().unwrap().len(), EVENTS.len());
    for (event, flag, timeout) in EVENTS {
        let hook = &value["hooks"][event][0];
        assert_eq!(value["hooks"][event].as_array().unwrap().len(), 1);
        assert!(hook.get("powershell").is_none(), "{event} kept PowerShell");
        assert!(hook.get("command").is_none(), "{event} has a shell command");
        assert_eq!(hook["type"], "command");
        assert_eq!(hook["exec"], json!(helper));
        assert_eq!(hook["args"], json!(["copilot-hook", "--event", flag]));
        assert_eq!(hook["timeoutSec"], timeout);
    }
    assert!(app.copilot_settings().enabled());
    assert!(app.copilot_hooks_ready());
    assert_eq!(copilot_state(&app, &binding), "installed");
}

#[test]
fn refresh_leaves_a_modified_or_foreign_hook_document_unchanged_and_not_ready() {
    let altered = |helper: &Path| {
        let mut value = legacy_windows_document(helper);
        let command = value["hooks"]["sessionStart"][0]["powershell"]
            .as_str()
            .unwrap()
            .to_owned();
        value["hooks"]["sessionStart"][0]["powershell"] = json!(format!("{command}; calc.exe"));
        value
    };
    let extra_user_hook = |helper: &Path| {
        let mut value = legacy_windows_document(helper);
        value["hooks"]["userPromptSubmitted"] =
            json!([{"type": "command", "powershell": "Write-Output personal", "timeoutSec": 5}]);
        value
    };
    let foreign = |_: &Path| json!({"version": 1, "hooks": {"preToolUse": []}});
    for (case, build) in [
        ("altered command", &altered as &dyn Fn(&Path) -> Value),
        ("extra user hook", &extra_user_hook),
        ("foreign document", &foreign),
    ] {
        let home = tempfile::tempdir().unwrap();
        let (app, binding) = fixture(home.path()).unwrap();
        select_copilot(&app, &binding);
        let hooks = write_hooks(&app, &build(&app.copilot_helper()));
        let original = fs::read(&hooks).unwrap();

        assert!(!app.refresh(Some(&binding)).is_empty(), "{case}");

        assert_eq!(fs::read(&hooks).unwrap(), original, "{case}");
        assert!(!app.copilot_settings().enabled(), "{case}");
        assert!(!app.copilot_hooks_ready(), "{case}");
        assert_ne!(copilot_state(&app, &binding), "installed", "{case}");
        for file in app.copilot_files() {
            assert!(!file.inspect(None).unwrap().present, "{case}");
        }
    }
}
