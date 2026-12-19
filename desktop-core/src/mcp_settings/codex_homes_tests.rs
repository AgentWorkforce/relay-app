//! Relay's hosted MCP entry in each Codex home (`codex_homes`).
use super::*;

/// An installer whose Codex home choices are kept, as the core keeps them.
fn installer(home: &Path) -> Installer {
    // No `codex` here: every case passes without running Codex, so an
    // entry is taken out only when it needs no MCP logout.
    let mut codex = CodexConfig::from_env(&|_| None, home);
    codex.executable = None;
    Installer::new(
        home.into(),
        codex,
        ClaudeConfig::resolve(&|_| None, home, &[]),
        OpenCodeConfig::from_env(&|_| None, home),
    )
    .with_codex_homes(agent_relay_node::relay::codex_dirs::CodexHomes::at(
        Some(home.join(".agent-relay/codex-homes.json")),
        Vec::new(),
    ))
}

/// Codex chosen and installed for `b`, as a signed-in refresh does.
fn install(app: &Installer, b: &Binding) {
    app.select(vec!["codex".into()], Some(b), None).unwrap();
    app.refresh(Some(b));
}

fn binding() -> Binding {
    Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: "workspace".into(),
        account_id: "account".into(),
    }
}

fn executable_helper(home: &Path) {
    let path = crate::probe_copy::destination(home);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "synthetic executable").unwrap();
    agent_relay_node::platform::fs::set_mode(&path, 0o700).unwrap();
}

/// A `.codex-<n>` home beside the default, counted once it holds a login.
fn sibling(root: &Path, name: &str) -> PathBuf {
    let home = root.join(name);
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("auth.json"), "{}").unwrap();
    home
}

fn has_entry(home: &Path, endpoint: &str) -> bool {
    fs::read_to_string(home.join("config.toml")).is_ok_and(|text| text.contains(endpoint))
}

#[test]
fn every_shared_codex_home_gets_the_entry_and_an_unshared_one_none() {
    let root = tempfile::tempdir().unwrap();
    let app = installer(root.path());
    let b = binding();
    let endpoint = b.endpoint().unwrap();
    executable_helper(root.path());
    fs::create_dir_all(&app.codex.home).unwrap();
    let second = sibling(root.path(), ".codex-2");
    let unshared = sibling(root.path(), ".codex-3");
    app.codex_homes
        .set_shared(&unshared.to_string_lossy(), false, &app.codex.home)
        .unwrap();
    install(&app, &b);
    assert!(has_entry(&app.codex.home, &endpoint));
    assert!(has_entry(&second, &endpoint));
    assert!(!unshared.join("config.toml").exists(), "never written");
    assert!(
        !unshared.join("agent-relay-mcp").exists(),
        "no helper in a home that is not shared"
    );
    let helper = b
        .helper(&crate::probe_copy::destination(root.path()))
        .unwrap();
    // Each home's entry runs its own helper: a private wrapper in that home
    // on Unix, the desktop's command itself on Windows.
    let config: toml_edit::DocumentMut = fs::read_to_string(second.join("config.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let written = config["mcp_servers"][app.server()]["http_headers_helper"]
        .as_str()
        .unwrap()
        .to_string();
    let credential_helper = format!("{helper} --provider codex");
    assert_eq!(
        written,
        codex_header_helper::expected(&second, app.server(), &credential_helper).unwrap()
    );
    #[cfg(unix)]
    assert!(written.starts_with(&*second.join("agent-relay-mcp").to_string_lossy()));
    #[cfg(windows)]
    assert_eq!(written, credential_helper);
    assert!(app.proof("codex", Some(&endpoint), Some(&helper)).1);
}

#[test]
fn unsharing_a_home_takes_its_entry_out_and_uninstall_clears_every_home() {
    let root = tempfile::tempdir().unwrap();
    let app = installer(root.path());
    let b = binding();
    let endpoint = b.endpoint().unwrap();
    executable_helper(root.path());
    fs::create_dir_all(&app.codex.home).unwrap();
    let second = sibling(root.path(), ".codex-2");
    install(&app, &b);
    assert!(has_entry(&second, &endpoint));
    app.codex_homes
        .set_shared(&second.to_string_lossy(), false, &app.codex.home)
        .unwrap();
    app.refresh(Some(&b));
    assert!(!has_entry(&second, &endpoint), "taken out once unshared");
    assert!(has_entry(&app.codex.home, &endpoint));
    app.codex_homes
        .set_shared(&second.to_string_lossy(), true, &app.codex.home)
        .unwrap();
    app.refresh(Some(&b));
    assert!(has_entry(&second, &endpoint));
    app.manage("codex", "uninstall", Some(&b), None).unwrap();
    assert!(!has_entry(&app.codex.home, &endpoint));
    assert!(!has_entry(&second, &endpoint));
}

#[test]
fn a_home_without_a_login_or_state_is_not_a_codex_home() {
    let root = tempfile::tempdir().unwrap();
    let app = installer(root.path());
    let b = binding();
    executable_helper(root.path());
    fs::create_dir_all(&app.codex.home).unwrap();
    let empty = root.path().join(".codex-9");
    fs::create_dir_all(&empty).unwrap();
    install(&app, &b);
    assert!(!empty.join("config.toml").exists());
}
