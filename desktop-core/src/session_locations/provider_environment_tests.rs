use super::*;
use std::collections::BTreeMap;

fn captured(environment: &[(&str, &str)]) -> SessionLocation {
    let table = processes();
    {
        let mut processes = table.processes.lock().unwrap();
        let owner = processes.get_mut(&30).unwrap();
        owner.cwd = Some("/projects/original".into());
        owner.environment = environment
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
    }
    from_process(&table, 501, 30).unwrap()
}

#[test]
fn provider_store_path_whitespace_is_identity_not_formatting() {
    let origin = captured(&[("CODEX_HOME", "/private/codex store ")]);
    assert_eq!(
        origin.provider_environment.unwrap()["CODEX_HOME"],
        "/private/codex store "
    );
    let empty = captured(&[("CODEX_HOME", "")]);
    assert_eq!(empty.provider_environment_known, Some(false));
}

#[test]
fn same_terminal_different_provider_stores_remain_distinct_locations() {
    let table = processes();
    {
        let mut processes = table.processes.lock().unwrap();
        let mut second = processes[&30].clone();
        second.start = 41;
        second
            .environment
            .insert("CODEX_HOME".into(), "/other/store".into());
        processes.insert(40, second);
    }
    let owners = [table.process(30).unwrap(), table.process(40).unwrap()];
    assert_eq!(locations(&table, 501, owners.into_iter()).len(), 2);
}

#[test]
fn provider_store_paths_survive_persistence_and_both_resume_hosts() {
    let origin = captured(&[
        ("CLAUDE_CONFIG_DIR", "/private/claude work"),
        ("CODEX_HOME", "/private/codex work"),
        ("CODEX_SQLITE_HOME", "/private/codex sqlite"),
        ("GROK_HOME", "/private/grok work"),
        ("SECRET_TOKEN", "must never persist"),
    ]);
    assert_eq!(origin.provider_environment_known, Some(true));
    let environment = origin.provider_environment.clone().unwrap();
    assert_eq!(environment.len(), 4);
    assert!(!serde_json::to_string(&origin)
        .unwrap()
        .contains("must never persist"));
    let dir = tempfile::tempdir().unwrap();
    save(
        &database(dir.path()).unwrap(),
        "codex",
        "id",
        &[origin.clone()],
    )
    .unwrap();
    let persisted = origins(&database(dir.path()).unwrap(), "codex", "id")
        .unwrap()
        .1
        .unwrap();
    assert_eq!(persisted.provider_environment, Some(environment.clone()));
    let mut report = stopped_report();
    report.latest = Some(persisted);
    for source in ["codex", "claude", "grok"] {
        for default_terminal in [false, true] {
            let mut request = open_request(source);
            request.use_default_terminal = default_terminal;
            let plan = resolve(&request, &report, planner::Platform::MacOS);
            assert_eq!(plan.action, SessionOpenAction::Resume);
            // This provider's own store is the core's answer, and its default
            // when the core names none; the others' are the original's.
            let mut expected = environment.clone();
            expected.retain(|key, _| !key.to_lowercase().starts_with(source));
            if source == "codex" {
                for key in ["CODEX_HOME", "CODEX_SQLITE_HOME"] {
                    expected.insert(key.into(), "/home/me/.codex".into());
                }
            }
            assert_eq!(plan.command.unwrap().environment, Some(expected));
            assert_eq!(plan.location.is_none(), default_terminal);
        }
    }
}

#[test]
fn an_unreadable_original_environment_resumes_with_the_store_the_core_found() {
    let table = processes();
    table.unreadable_environment.lock().unwrap().insert(30);
    let origin = from_process(&table, 501, 30).unwrap();
    assert_eq!(origin.provider_environment_known, Some(false));
    assert_eq!(origin.provider_environment, None);
    let mut report = stopped_report();
    report.latest = Some(origin);
    let mut surfaces = stopped_surfaces("claude");
    let store = BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), "/private/claude".to_owned())]);
    surfaces.surfaces[1].command.as_mut().unwrap().env = store.clone();
    for default_terminal in [false, true] {
        let mut request = open_request("claude");
        request.use_default_terminal = default_terminal;
        let plan = planner::resolve(&request, &report, &surfaces, planner::Platform::MacOS);
        assert_eq!(plan.action, SessionOpenAction::Resume);
        assert_eq!(plan.command.unwrap().environment, Some(store.clone()));
    }
}

#[test]
fn effective_defaults_follow_original_home_and_override_precedence() {
    let origin = captured(&[("HOME", "/original home"), ("CODEX_HOME", "~/codex-work")]);
    let environment = origin.provider_environment.unwrap();
    assert_eq!(environment["CLAUDE_CONFIG_DIR"], "/original home/.claude");
    assert_eq!(environment["CODEX_HOME"], "/original home/codex-work");
    assert_eq!(
        environment["CODEX_SQLITE_HOME"],
        "/original home/codex-work"
    );
    assert_eq!(environment["GROK_HOME"], "/original home/.grok");
    assert!(!environment.contains_key("HOME"));
    let origin = captured(&[("CODEX_HOME", "relative-store")]);
    assert_eq!(
        origin.provider_environment.unwrap()["CODEX_HOME"],
        "/projects/original/relative-store"
    );
}

#[test]
fn known_empty_environment_is_distinct_from_invalid_capture() {
    let empty = captured(&[]);
    assert_eq!(empty.provider_environment, Some(BTreeMap::new()));
    assert_eq!(empty.provider_environment_known, Some(true));
    let invalid = captured(&[("CODEX_HOME", "~/unknown-home")]);
    assert_eq!(invalid.provider_environment_known, Some(false));
}

#[test]
fn stopped_desktop_link_has_an_explicit_alternative_but_live_link_never_does() {
    let mut origin = captured(&[("CLAUDE_CONFIG_DIR", "/private/claude-work")]);
    origin.application = "Claude".into();
    origin.tty = None;
    origin.resume_capability = Some("desktop".into());
    let mut report = stopped_report();
    report.latest = Some(origin.clone());
    let recorded = recorded_surfaces();
    let mut request = open_request("claude");
    let plan = planner::resolve(&request, &report, &recorded, planner::Platform::MacOS);
    assert_eq!(plan.action, SessionOpenAction::OpenLink);
    assert!(plan.can_resume_default);
    assert!(plan.location.is_none());
    request.use_default_terminal = true;
    let plan = planner::resolve(&request, &report, &recorded, planner::Platform::MacOS);
    assert_eq!(plan.action, SessionOpenAction::Resume);
    report.running = true;
    report.current = vec![origin];
    let running = running_surfaces(recorded.surfaces[0].url.as_deref());
    let plan = planner::resolve(&request, &report, &running, planner::Platform::MacOS);
    assert_eq!(plan.action, SessionOpenAction::OpenLink);
    assert!(!plan.can_resume_default);
    assert!(plan.command.is_none());
}

#[test]
fn a_link_offers_no_terminal_fallback_the_core_refuses() {
    let report = stopped_report();
    let mut surfaces = recorded_surfaces();
    surfaces.surfaces[1].available = false;
    surfaces.surfaces[1].command = None;
    let request = open_request("claude");
    let plan = planner::resolve(&request, &report, &surfaces, planner::Platform::MacOS);
    assert_eq!(plan.action, SessionOpenAction::OpenLink);
    assert!(!plan.can_resume_default);
}
