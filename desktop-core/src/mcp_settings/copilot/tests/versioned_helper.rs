//! A Windows update installs the new version in its own folder beside the
//! previous one. Copilot's files written by the previous version name its
//! core, and the new version moves all of them to its own in one refresh.
use super::*;

const TREE: &str = r"AgentRelay-Windows-x64\bin\agent-relay-probe.exe";

/// A synthetic core at `<parent>\<version>\AgentRelay-Windows-x64\bin\…`.
fn core(parent: &Path, version: &str) -> PathBuf {
    let core = parent.join(version).join(TREE);
    fs::create_dir_all(core.parent().unwrap()).unwrap();
    fs::write(&core, "synthetic executable").unwrap();
    core
}

/// The three files that name the core: the Copilot harness's MCP entry,
/// the public hooks and the MCP observer.
fn named_files(app: &Installer) -> [PathBuf; 3] {
    [
        app.native.locations.copilot_harness.clone(),
        app.copilot_config().hooks_file(),
        app.copilot_observer_path(),
    ]
}

/// The previous version's install, with the person's own MCP server and
/// Copilot hooks beside Agent Relay's.
fn installed_by(core: &Path) -> (tempfile::TempDir, Installer, Binding) {
    let home = tempfile::tempdir().unwrap();
    let (app, binding) = fixture(home.path()).unwrap();
    let app = app.with_copilot_executable(Some(core.to_path_buf()));
    let config = &app.native.locations.copilot_harness;
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(config, r#"{"mcpServers":{"mine":{"command":"mine"}}}"#).unwrap();
    app.select(vec!["copilot".into()], Some(&binding), None)
        .unwrap();
    app.set_provider_credentials(
        &binding,
        BTreeMap::from([("copilot".into(), "copilot-fixture-grant".into())]),
    );
    assert!(app.refresh(Some(&binding)).is_empty());
    let mine = app
        .copilot_config()
        .hooks_file()
        .with_file_name("mine.json");
    fs::write(&mine, r#"{"version":1,"hooks":{"preToolUse":[]}}"#).unwrap();
    for path in named_files(&app) {
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(&json_text(core)), "{}", path.display());
    }
    (home, app, binding)
}

/// A path as it appears inside a JSON string, backslashes escaped.
fn json_text(path: &Path) -> String {
    serde_json::to_string(path.to_str().unwrap())
        .unwrap()
        .trim_matches('"')
        .to_owned()
}

/// The previous version's config is moved by one call of either entry
/// point: the startup and periodic refresh, or repair (the Fix button).
#[derive(Clone, Copy, Debug)]
enum Entry {
    Refresh,
    Repair,
}

impl Entry {
    /// Runs the entry point once; whether Copilot came out installed.
    fn run(self, app: &Installer, binding: &Binding) -> bool {
        match self {
            Self::Refresh => app.refresh(Some(binding)).is_empty(),
            Self::Repair => {
                let report = app
                    .manage("copilot", "repair", Some(binding), Some("ready".into()))
                    .unwrap();
                let row = report.tools.iter().find(|row| row.id == "copilot").unwrap();
                assert!(row.selected);
                row.state == "installed"
            }
        }
    }
}

const ENTRIES: [Entry; 2] = [Entry::Refresh, Entry::Repair];

#[test]
fn an_update_moves_all_three_files_to_the_new_versions_core() {
    for entry in ENTRIES {
        let installs = tempfile::tempdir().unwrap();
        let root = installs.path().join(r"Local\Programs\AgentRelay");
        let previous = core(&root, "2026.12.12");
        let current = core(&root, "2026.12.13");
        let (_home, app, binding) = installed_by(&previous);
        let app = app.with_copilot_executable(Some(current.clone()));

        assert!(entry.run(&app, &binding), "{entry:?}");
        for path in named_files(&app) {
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                text.contains(&json_text(&current)),
                "{entry:?} {}",
                path.display()
            );
            assert!(!text.contains("2026.12.12"), "{entry:?} {}", path.display());
        }
        let config: Value =
            json5::from_str(&fs::read_to_string(&app.native.locations.copilot_harness).unwrap())
                .unwrap();
        assert_eq!(config["mcpServers"]["mine"], json!({"command":"mine"}));
        assert_eq!(
            config["mcpServers"][COPILOT_MCP_SERVER]["command"],
            json!(current)
        );
        let mine = app
            .copilot_config()
            .hooks_file()
            .with_file_name("mine.json");
        assert_eq!(
            fs::read_to_string(mine).unwrap(),
            r#"{"version":1,"hooks":{"preToolUse":[]}}"#
        );
        assert!(app.copilot_hooks_ready(), "{entry:?}");
        assert!(app.copilot_observer().enabled(), "{entry:?}");
    }
}

#[test]
fn a_core_outside_the_install_root_stays_foreign_and_untouched() {
    for entry in ENTRIES {
        let installs = tempfile::tempdir().unwrap();
        let local = installs.path().join("Local");
        let current = core(&local.join(r"Programs\AgentRelay"), "2026.12.13");
        for other in [
            // A different install root.
            core(&installs.path().join("Other"), "2026.12.12"),
            // A different product's folder beside this one.
            core(&local.join(r"Programs\Example Desktop"), "2026.12.12"),
            // One directory deeper under this install root.
            core(&local.join(r"Programs\AgentRelay\nested"), "2026.12.12"),
        ] {
            let (_home, app, binding) = installed_by(&other);
            let files = named_files(&app);
            let before: Vec<_> = files.iter().map(|p| fs::read(p).unwrap()).collect();
            let app = app.with_copilot_executable(Some(current.clone()));

            assert!(!entry.run(&app, &binding), "{entry:?} {}", other.display());
            let after: Vec<_> = files.iter().map(|p| fs::read(p).unwrap()).collect();
            assert_eq!(before, after, "{entry:?} {}", other.display());
        }
    }
}
