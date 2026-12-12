use super::*;

const RELEASE: &str = "2026.12.6";
const DEV: &str = "2026.12.6-dev+4c83259c";
const PRODUCTION_SITE: &str = "https://agentrelay.com";
const DEV_SITE: &str = "http://localhost:3100";

fn home() -> &'static Path {
    Path::new("/home/me")
}

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn production_beta_and_profile_builds_keep_the_installed_roots() {
    for data in [
        None,
        Some(Path::new("/home/me/.local/share/com.agentrelay.desktop")),
        Some(Path::new(
            "/Users/me/Library/Application Support/com.agentrelay.desktop",
        )),
        Some(Path::new(
            "/home/me/.local/share/com.agentrelay.desktop.devaws",
        )),
    ] {
        for version in [RELEASE, "2026.12.7-beta.1", "agent-relay-probe 2026.12.6"] {
            for site in [PRODUCTION_SITE, "https://relay.example.test"] {
                let scope = Scope::for_build(data, version, site);
                assert_eq!(scope, Scope::Installed, "{data:?} {version} {site}");
                // Byte for byte what every build used before.
                assert_eq!(
                    scope.collector_root(home()),
                    Path::new("/home/me/.agentworkforce/probe")
                );
                assert_eq!(
                    scope.state_root(home()),
                    Path::new("/home/me/.agentworkforce")
                );
            }
        }
    }
}

#[test]
fn a_development_build_never_shares_the_installed_roots() {
    let collectors = Path::new("/home/me/.agentworkforce/probe.dev");
    let state = Path::new("/home/me/.agentworkforce/dev");
    // A source build under its own XDG dirs: the data directory keeps the
    // production name and only the version says dev (the 2026-12-09 case).
    let xdg = Path::new("/tmp/dev-xdg/share/com.agentrelay.desktop");
    // Agent Relay Dev on macOS: a release version, the `.dev` data dir.
    let mac = Path::new("/Users/me/Library/Application Support/com.agentrelay.desktop.dev");
    for (data, version, site) in [
        (Some(xdg), DEV, PRODUCTION_SITE),
        (None, DEV, PRODUCTION_SITE),
        (Some(mac), RELEASE, DEV_SITE),
        (Some(mac), RELEASE, PRODUCTION_SITE),
        // Agent Relay Dev's helper run on its own: a release version and no
        // data directory; only the loopback site built in says Dev.
        (None, RELEASE, DEV_SITE),
        (None, RELEASE, "http://127.0.0.1:3100"),
    ] {
        let scope = Scope::for_build(data, version, site);
        assert_eq!(scope, Scope::Development, "{data:?} {version} {site}");
        assert_eq!(scope.collector_root(home()), collectors);
        assert_eq!(scope.state_root(home()), state);
    }
    let installed = Scope::Installed;
    assert_ne!(installed.collector_root(home()), collectors);
    assert_ne!(installed.state_root(home()), state);
}

#[test]
fn only_an_http_loopback_site_is_agent_relay_devs() {
    for site in [DEV_SITE, "http://127.0.0.1:3100", "http://localhost"] {
        assert!(is_loopback_site(site), "{site}");
    }
    for site in [
        PRODUCTION_SITE,
        "https://localhost:3100",
        "http://localhost.example.test",
        "https://relay.example.test",
        "",
    ] {
        assert!(!is_loopback_site(site), "{site}");
    }
}

#[test]
fn a_helper_on_its_own_uses_its_scopes_data_directory() {
    let installed = Scope::Installed.default_app_data_dir(&no_env, home());
    assert_eq!(
        installed,
        app_store::default_data_dir(&no_env, home()),
        "the installed app's default is unchanged"
    );
    let dev = Scope::Development.default_app_data_dir(&no_env, home());
    assert_eq!(dev, installed.with_file_name("com.agentrelay.desktop.dev"));
    assert_eq!(Scope::of(Some(&dev)), Scope::Development);
}

/// The core picks its probe root from its resolved data directory
/// (`sources::probe_root`) and passes that directory to every helper in
/// `AGENT_RELAY_APP_DATA_DIR`, which a helper ignores when relative. The
/// core resolves a relative `--app-data-dir` (a LaunchAgent's) to an
/// absolute one first, so both always pick the same roots.
#[test]
fn the_core_and_its_helpers_agree_on_the_roots() {
    for (argument, version, site) in [
        (None, RELEASE, PRODUCTION_SITE),
        (Some("com.agentrelay.desktop.dev"), RELEASE, DEV_SITE),
        (Some("com.agentrelay.desktop.dev"), RELEASE, PRODUCTION_SITE),
        (
            Some("com.agentrelay.desktop.devaws"),
            RELEASE,
            PRODUCTION_SITE,
        ),
        (Some("com.agentrelay.desktop.devaws"), DEV, PRODUCTION_SITE),
        (Some("/srv/relay/app-data"), RELEASE, PRODUCTION_SITE),
    ] {
        let resolved = app_store::resolve_data_dir(argument.map(Path::new), &no_env, home());
        assert!(resolved.is_absolute(), "{argument:?}");
        let core = Scope::for_build(Some(&resolved), version, site);
        let passed = child_app_data_dir(Some(resolved.clone().into_os_string()));
        assert_eq!(passed.as_deref(), Some(resolved.as_path()), "{argument:?}");
        let helper = Scope::for_build(passed.as_deref(), version, site);
        assert_eq!(core, helper, "{argument:?} {version} {site}");
        assert_eq!(core.collector_root(home()), helper.collector_root(home()));
        assert_eq!(core.state_root(home()), helper.state_root(home()));
    }
    // A relative value never reaches a helper from the core; one set by
    // hand is ignored rather than resolved against the working directory.
    assert_eq!(
        child_app_data_dir(Some("com.agentrelay.desktop.dev".into())),
        None
    );
}

#[test]
fn snapshot_sources_belong_to_their_state_root() {
    let production = Path::new("/home/me/.agentworkforce");
    assert_eq!(
        collector_roots_of_state(production),
        vec![production.join("probe")]
    );
    let dev = Path::new("/home/me/.agentworkforce/dev");
    assert_eq!(
        collector_roots_of_state(dev),
        vec![
            dev.join("probe"),
            PathBuf::from("/home/me/.agentworkforce/probe.dev")
        ]
    );
    assert_eq!(
        development_state_of_install(Path::new("/home/me/.agentworkforce/probe.dev/abc")),
        Some(dev.to_path_buf())
    );
    assert_eq!(
        development_state_of_install(Path::new("/home/me/.agentworkforce/probe/abc")),
        None
    );
}

#[test]
fn an_install_honours_its_own_builds_reset_baseline() {
    assert_eq!(
        reset_baseline_of_install_db(
            Path::new("/home/me/.agentworkforce/probe/abc/history.db"),
            home()
        ),
        Path::new("/home/me/.agentworkforce/session-reset-baseline.json")
    );
    assert_eq!(
        reset_baseline_of_install_db(
            Path::new("/home/me/.agentworkforce/probe.dev/abc/history.db"),
            home()
        ),
        Path::new("/home/me/.agentworkforce/dev/session-reset-baseline.json")
    );
}
