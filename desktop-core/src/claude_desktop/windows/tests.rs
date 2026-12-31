use super::*;

fn home() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn root(home: &tempfile::TempDir) -> PathBuf {
    home.path().canonicalize().unwrap()
}

fn create(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
}

fn layout(home: &Path) -> Layout {
    Layout::discover(home, &|_| None)
}

#[test]
fn store_install_uses_its_existing_profile_for_native_setup_and_history() {
    let home = home();
    let root = root(&home);
    let store = root.join("AppData/Local").join(STORE_PROFILE);
    create(&store);
    let before = std::fs::read_dir(&store).unwrap().count();
    let found = layout(&root);
    assert!(found.installed);
    assert_eq!(found.config, Some(store.join(CONFIG)));
    assert!(found.caches.contains(&store));
    assert_eq!(std::fs::read_dir(store).unwrap().count(), before);
    assert!(!root.join("AppData/Roaming/Claude").exists());
}

#[test]
fn classic_install_preserves_the_roaming_configuration_path() {
    let home = home();
    let root = root(&home);
    create(&root.join("AppData/Local/AnthropicClaude"));
    let found = layout(&root);
    assert!(found.installed);
    assert_eq!(
        found.config,
        Some(root.join("AppData/Roaming/Claude").join(CONFIG))
    );
}

#[test]
fn two_profiles_refuse_configuration_without_hiding_the_install() {
    let home = home();
    let root = root(&home);
    create(&root.join("AppData/Local").join(STORE_PROFILE));
    create(&root.join("AppData/Local/AnthropicClaude"));
    create(&root.join("AppData/Roaming/Claude"));
    let found = layout(&root);
    assert!(found.installed);
    assert!(found.config.is_none());
    assert_eq!(found.caches.len(), 2);
}

#[test]
fn a_store_upgrade_ignores_stale_classic_data_as_a_native_target() {
    let home = home();
    let root = root(&home);
    let store = root.join("AppData/Local").join(STORE_PROFILE);
    let classic = root.join("AppData/Roaming/Claude");
    create(&store);
    create(&classic);
    let stale = classic.join(CONFIG);
    std::fs::write(&stale, "retained classic configuration").unwrap();
    let found = layout(&root);
    assert!(found.installed);
    assert_eq!(found.config, Some(store.join(CONFIG)));
    assert!(found.caches.contains(&classic));
    assert!(found.caches.contains(&store));
    assert_eq!(
        std::fs::read_to_string(stale).unwrap(),
        "retained classic configuration"
    );
    assert!(!store.join(CONFIG).exists());
}

#[test]
fn unrelated_store_folders_and_logs_do_not_establish_an_install() {
    let home = home();
    let root = root(&home);
    create(&root.join("AppData/Local/Claude-Data/claude_other"));
    create(&root.join("AppData/Local/Claude/logs"));
    let found = layout(&root);
    assert!(!found.installed);
    assert!(found.config.is_none());
}

#[test]
fn redirected_appdata_bases_are_used_without_process_environment_changes() {
    let home = home();
    let root = root(&home);
    let local = root.join("local-custom");
    let roaming = root.join("roaming-custom");
    create(&local.join(STORE_PROFILE));
    let found = Layout::discover(&root, &|key| match key {
        "LOCALAPPDATA" => Some(local.to_string_lossy().into_owned()),
        "APPDATA" => Some(roaming.to_string_lossy().into_owned()),
        _ => None,
    });
    assert!(found.installed);
    assert_eq!(found.config, Some(local.join(STORE_PROFILE).join(CONFIG)));
}

#[test]
fn relative_appdata_and_files_in_place_of_directories_refuse() {
    let home = home();
    let root = root(&home);
    create(&root.join("AppData/Local").join(STORE_PROFILE));
    let relative = Layout::discover(&root, &|key| (key == "APPDATA").then(|| "relative".into()));
    assert!(!relative.installed);
    assert!(relative.config.is_none());
    create(&root.join("AppData/Roaming"));
    std::fs::write(root.join("AppData/Roaming/Claude"), "not a directory").unwrap();
    assert!(layout(&root).config.is_none());
}

#[test]
fn a_directory_in_place_of_the_configuration_refuses() {
    let home = home();
    let root = root(&home);
    let store = root.join("AppData/Local").join(STORE_PROFILE);
    create(&store.join(CONFIG));
    assert!(layout(&root).config.is_none());
}

#[cfg(unix)]
#[test]
fn symlinked_profile_or_configuration_is_never_a_write_target() {
    use std::os::unix::fs::symlink;
    let home = home();
    let root = root(&home);
    let store = root.join("AppData/Local").join(STORE_PROFILE);
    create(store.parent().unwrap());
    let other = root.join("other");
    create(&other);
    symlink(&other, &store).unwrap();
    assert!(layout(&root).config.is_none());
    std::fs::remove_file(&store).unwrap();
    create(&store);
    symlink(other.join(CONFIG), store.join(CONFIG)).unwrap();
    let found = layout(&root);
    assert!(found.installed);
    assert!(found.config.is_none());
}
