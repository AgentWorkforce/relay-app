use super::*;
fn scope() -> Scope {
    Scope {
        site: "https://example.test".into(),
        workspace: "one".into(),
        account: "person".into(),
    }
}
fn choice() -> Choice {
    Choice::new(
        scope(),
        "generation-one",
        entry(
            "agent-relay-devin-profile",
            Path::new("/managed/probe"),
            &["devin-acp".into()],
        ),
    )
    .unwrap()
}
#[test]
fn unprepared_choices_do_not_admit_and_prepared_defaults_match_only_the_exact_binding() {
    let mut c = choice();
    assert!(!c.admits(&scope(), "generation-one"));
    c.enabled = true;
    assert!(c.admits(&scope(), "generation-one"));
    for field in [0, 1, 2] {
        let mut s = scope();
        match field {
            0 => s.site = "https://other.test".into(),
            1 => s.workspace = "other".into(),
            _ => s.account = "other".into(),
        }
        assert!(!c.admits(&s, "generation-one"));
    }
    assert!(!c.admits(&scope(), "replaced"));
}
#[test]
fn local_registry_preserves_builtin_team_and_unrelated_entries() {
    let c = choice();
    let old = json!({"version":"1.0.0","agents":[{"id":"devin-cli","distribution":{"binary":{"darwin-aarch64":{"cmd":"devin"}}}},{"id":"team-approved","custom":true}],"extensions":[{"name":"person-extension"}],"future":{"kept":true}});
    let new: Value = serde_json::from_slice(
        &registry(Some(&serde_json::to_vec(&old).unwrap()), &c, None, true).unwrap(),
    )
    .unwrap();
    assert_eq!(new["agents"][0], old["agents"][0]);
    assert_eq!(new["agents"][1], old["agents"][1]);
    assert_eq!(new["extensions"], old["extensions"]);
    assert_eq!(new["future"], old["future"]);
    assert_eq!(new["agents"].as_array().unwrap().len(), 3);
}
#[test]
fn an_edited_or_duplicated_managed_entry_is_not_reported_prepared() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("registry.json");
    let c = choice();
    assert!(!registry_matches(&path, &c.entry).unwrap());
    let root = json!({"version":"1.0.0","agents":[c.entry]});
    fs::write(&path, serde_json::to_vec(&root).unwrap()).unwrap();
    assert!(registry_matches(&path, &c.entry).unwrap());
    let mut edited = root.clone();
    edited["agents"][0]["distribution"] = json!({"foreign":true});
    fs::write(&path, serde_json::to_vec(&edited).unwrap()).unwrap();
    assert!(!registry_matches(&path, &c.entry).unwrap());
    let duplicate = json!({"version":"1.0.0","agents":[c.entry,c.entry]});
    fs::write(&path, serde_json::to_vec(&duplicate).unwrap()).unwrap();
    assert!(!registry_matches(&path, &c.entry).unwrap());
}
#[test]
fn edited_or_foreign_colliding_entry_is_never_replaced() {
    let c = choice();
    let mut foreign = c.entry.clone();
    foreign["description"] = json!("person changed this");
    let current = serde_json::to_vec(&json!({"version":"1.0.0","agents":[foreign]})).unwrap();
    assert!(registry(Some(&current), &c, None, true).is_err());
    assert!(registry(Some(&current), &c, Some(&c), false).is_err());
}
#[cfg(unix)]
#[test]
fn choosing_wake_up_changes_only_its_state_and_local_registry_and_keeps_a_backup() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("settings/devin-wake.json");
    let reg = home.path().join("local-acp/registry.json");
    directory(reg.parent().unwrap()).unwrap();
    let original = b"{\"version\":\"1.0.0\",\"agents\":[],\"extensions\":[{\"kept\":true}]}";
    fs::write(&reg, original).unwrap();
    let related = home.path().join("other-settings.json");
    let unchanged=b"{\"messages\":true,\"full_access\":false,\"capture\":false,\"uploads\":false,\"paused\":true}";
    fs::write(&related, unchanged).unwrap();
    let enabled = configure(&state, &reg, choice(), true, None).unwrap();
    assert!(enabled.admits(&scope(), "generation-one"));
    assert_eq!(fs::read(&related).unwrap(), unchanged);
    let backups: Vec<_> = fs::read_dir(reg.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("registry.agent-relay-backup-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(backups[0].path()).unwrap(), original);
    let off = configure(&state, &reg, choice(), false, None).unwrap();
    assert!(!off.enabled);
    assert_eq!(fs::read(&related).unwrap(), unchanged);
    let root: Value = serde_json::from_slice(&fs::read(reg).unwrap()).unwrap();
    assert_eq!(root["agents"], json!([]));
    assert_eq!(root["extensions"], json!([{"kept":true}]));
}
#[cfg(unix)]
#[test]
fn failed_registry_write_leaves_admission_off() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("settings/devin-wake.json");
    let reg = home.path().join("registry.json");
    fs::write(&reg, b"not a registry").unwrap();
    assert!(configure(&state, &reg, choice(), true, None).is_err());
    assert!(!load(&state).unwrap().unwrap().enabled);
    assert_eq!(fs::read(reg).unwrap(), b"not a registry");
}
#[cfg(unix)]
#[test]
fn a_registry_symlink_is_refused_without_touching_its_target() {
    let home = tempfile::tempdir().unwrap();
    let target = home.path().join("team-registry.json");
    fs::write(&target, b"team managed").unwrap();
    let reg = home.path().join("registry.json");
    std::os::unix::fs::symlink(&target, &reg).unwrap();
    assert!(configure(
        &home.path().join("state/choice.json"),
        &reg,
        choice(),
        true,
        None
    )
    .is_err());
    assert_eq!(fs::read(target).unwrap(), b"team managed");
}
#[cfg(unix)]
#[test]
fn disabling_before_install_never_creates_a_registry() {
    let home = tempfile::tempdir().unwrap();
    let reg = home.path().join("not-installed/registry.json");
    let state = home.path().join("state/choice.json");
    assert!(
        !configure(&state, &reg, choice(), false, None)
            .unwrap()
            .enabled
    );
    assert!(!reg.exists());
}
#[cfg(unix)]
#[test]
fn failed_replacement_retains_old_entry_identity_for_repair() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("acp/registry.json");
    let old = configure(&state, &reg, choice(), true, None).unwrap();
    let mut next = choice();
    next.generation = "generation-two".into();
    next.entry["description"] = json!("Updated Relay entry");
    let original = fs::read(&reg).unwrap();
    fs::write(&reg, b"invalid current registry").unwrap();
    assert!(configure(&state, &reg, next.clone(), true, None).is_err());
    let stopped = load(&state).unwrap().unwrap();
    assert!(!stopped.enabled);
    assert_eq!(stopped.entry, next.entry);
    assert_eq!(stopped.generation, next.generation);
    assert!(stopped.owned_entries.contains(&old.entry));
    fs::write(&reg, original).unwrap();
    let repaired = configure(&state, &reg, next, true, None).unwrap();
    assert!(repaired.admits(&scope(), "generation-two"));
}
#[cfg(unix)]
#[test]
fn setup_lock_symlink_is_refused_without_chmod_or_write() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    directory(state.parent().unwrap()).unwrap();
    let target = home.path().join("unrelated");
    fs::write(&target, b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, state.with_extension("lock")).unwrap();
    assert!(configure(
        &state,
        &home.path().join("registry.json"),
        choice(),
        true,
        None
    )
    .is_err());
    assert_eq!(fs::read(target).unwrap(), b"untouched");
    assert!(!state.exists());
}
#[cfg(unix)]
#[test]
fn connecting_enables_wake_by_default_without_a_second_opt_in() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("acp/registry.json");
    let connected = configure(&state, &reg, choice(), true, None).unwrap();
    assert_eq!(connected.preference, None);
    assert!(connected.admits(&scope(), "generation-one"));
}
#[cfg(unix)]
#[test]
fn explicit_off_survives_repair_reconnect_and_workspace_changes() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("acp/registry.json");
    configure(&state, &reg, choice(), true, None).unwrap();
    let off = configure(&state, &reg, choice(), true, Some(false)).unwrap();
    assert!(!off.enabled);
    let registry: Value = serde_json::from_slice(&fs::read(&reg).unwrap()).unwrap();
    assert_eq!(
        registry["agents"].as_array().unwrap().len(),
        1,
        "wake off does not remove the provider from a live conversation"
    );
    assert!(
        !configure(&state, &reg, choice(), true, None)
            .unwrap()
            .enabled
    );
    configure(&state, &reg, choice(), false, None).unwrap();
    let mut another = choice();
    another.scope.workspace = "other workspace".into();
    another.generation = "generation-two".into();
    assert!(
        !configure(&state, &reg, another.clone(), true, None)
            .unwrap()
            .enabled
    );
    assert!(
        configure(&state, &reg, another, true, Some(true))
            .unwrap()
            .enabled
    );
}

#[cfg(unix)]
#[test]
fn restart_after_registry_replacement_recognizes_the_owned_successor() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("acp/registry.json");
    let old = configure(&state, &reg, choice(), true, None).unwrap();
    let mut next = choice();
    next.scope.workspace = "successor workspace".into();
    next.generation = "generation-successor".into();
    next.entry["description"] = json!("Successor entry");
    next.owned_entries.push(old.entry.clone());
    // Exact crash point: the successor intent is durable and the registry
    // contains it, but final enabled publication has not happened.
    fs::write(&state, serde_json::to_vec(&next).unwrap()).unwrap();
    let before = fs::read(&reg).unwrap();
    let installed = registry(Some(&before), &next, Some(&old), true).unwrap();
    fs::write(&reg, installed).unwrap();
    let repaired = configure_with(&state, Some(&reg), true, None, |previous| {
        let previous = previous.unwrap();
        assert_eq!(previous.generation, "generation-successor");
        assert!(!previous.enabled);
        Ok(previous.clone())
    })
    .unwrap();
    assert!(repaired.admits(&next.scope, "generation-successor"));
    assert!(repaired.owned_entries.is_empty());
    assert!(registry_matches(&reg, &next.entry).unwrap());
}

#[cfg(unix)]
#[test]
fn concurrent_first_refreshes_select_one_generation_under_the_setup_lock() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("acp/registry.json");
    let ready = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let state = state.clone();
            let reg = reg.clone();
            let ready = ready.clone();
            std::thread::spawn(move || {
                ready.wait();
                configure_with(&state, Some(&reg), true, None, |previous| {
                    let generation = previous
                        .map(|p| p.generation.clone())
                        .unwrap_or_else(agent_relay_node::relay::store::random_uuid);
                    let mut selected = choice();
                    selected.generation = generation.clone();
                    selected.entry["description"] = json!(generation);
                    Ok(selected)
                })
                .unwrap()
            })
        })
        .collect();
    let choices: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(choices[0].generation, choices[1].generation);
    assert_eq!(choices[0].entry, choices[1].entry);
    assert!(registry_matches(&reg, &choices[0].entry).unwrap());
}

#[cfg(unix)]
#[test]
fn off_is_durable_before_a_registry_failure_and_survives_retry() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state/choice.json");
    let reg = home.path().join("registry.json");
    fs::write(&reg, b"not a registry").unwrap();
    assert!(configure(&state, &reg, choice(), false, Some(false)).is_err());
    let stopped = load(&state).unwrap().unwrap();
    assert_eq!(stopped.preference, Some(false));
    assert!(!stopped.enabled);
    fs::remove_file(&reg).unwrap();
    let repaired = configure(&state, &reg, choice(), true, None).unwrap();
    assert_eq!(repaired.preference, Some(false));
    assert!(!repaired.admits(&scope(), "generation-one"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        fs::metadata(&state).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(state.with_extension("lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}
