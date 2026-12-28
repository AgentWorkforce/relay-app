use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct MemoryKeychain(Mutex<BTreeMap<String, Secret>>);

impl Keychain for MemoryKeychain {
    fn read(&self, key: &str) -> Result<Option<Secret>, String> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    fn write(&self, key: &str, value: &Secret) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

fn pairings(keychain: &Arc<MemoryKeychain>) -> Pairing {
    Pairing {
        account: Weak::new(),
        app_data: PathBuf::from("/test/Desktop"),
        keychain: keychain.clone(),
        cached: Mutex::default(),
        pending: Mutex::default(),
        changes: Arc::new(tokio::sync::Mutex::new(())),
    }
}

fn authorized(id: &str) -> oauth::Authorized {
    oauth::Authorized {
        client_id: "desktop-client".into(),
        token: format!("bearer-for-{id}"),
        expires_at: 110,
        environment_id: id.into(),
    }
}

const MCP: &str = "http://127.0.0.1:3773/mcp";

#[test]
fn signed_out_harness_and_bridge_return_no_pairing() {
    let pairing = Arc::new(pairings(&Arc::new(MemoryKeychain::default())));
    let access = Access(Mutex::new(Arc::downgrade(&pairing)));
    assert!(access.credential().is_none());
    let status = pairing.status().unwrap();
    assert_eq!(status.state, "off");
    assert!(status.server_url.is_none());
    assert!(!status.pending && !status.full_access);
}

#[test]
fn pairing_persists_only_in_its_desktop_profiles_keychain_slot() {
    let keychain = Arc::new(MemoryKeychain::default());
    let config = pairings(&keychain);
    let app = &config.app_data;
    let profile = Profile::new(app, "https://relay.test", "workspace", "alice", 1);
    let alternate = [
        Profile::new(app, "https://relay.test", "workspace", "bob", 1),
        Profile::new(app, "https://relay.test", "other", "alice", 1),
        Profile::new(app, "https://other.test", "workspace", "alice", 1),
        Profile::new(
            Path::new("/test/Alpha"),
            "https://relay.test",
            "workspace",
            "alice",
            1,
        ),
    ];
    let saved = Saved::authorize(MCP.into(), authorized("env-alpha"), None);
    let sign_in = saved.sign_in.clone();
    config.save(&profile, Some(saved)).unwrap();
    for other in alternate {
        assert!(config.current(&other).unwrap().is_none());
    }
    let reopened = pairings(&keychain);
    let recovered = reopened.current(&profile).unwrap().unwrap();
    assert_eq!(recovered.environment_id, "env-alpha");
    let credential = recovered.credential(109).unwrap();
    assert_eq!(credential.sign_in, sign_in);
    assert_eq!(
        credential.expected_environment.as_deref(),
        Some("env-alpha")
    );
    assert!(recovered.credential(110).is_none());
    reopened.save(&profile, None).unwrap();
    assert!(pairings(&keychain).current(&profile).unwrap().is_none());
}

#[test]
fn reauthorization_has_a_fresh_id_and_full_access_is_environment_specific() {
    let mut first = Saved::authorize(MCP.into(), authorized("env-one"), None);
    assert!(!first.credential(100).unwrap().full_access);
    first.full_access = true;
    let replacement = Saved::authorize(MCP.into(), authorized("env-one"), Some(&first));
    assert_ne!(replacement.sign_in, first.sign_in);
    assert!(replacement.credential(100).unwrap().full_access);
    let other_env = Saved::authorize(MCP.into(), authorized("env-two"), Some(&first));
    let other_server = Saved::authorize(
        "http://127.0.0.1:3774/mcp".into(),
        authorized("env-one"),
        Some(&first),
    );
    assert!(!other_env.credential(100).unwrap().full_access);
    assert!(!other_server.credential(100).unwrap().full_access);
    first.enabled = false;
    assert!(first.credential(100).is_none());
}

#[test]
fn a_stale_pairing_selection_cannot_target_a_replacement() {
    let config = pairings(&Arc::new(MemoryKeychain::default()));
    let profile = Profile::new(
        &config.app_data,
        "https://relay.test",
        "workspace",
        "alice",
        1,
    );
    let first = Saved::authorize(MCP.into(), authorized("env-one"), None);
    let replacement = Saved::authorize(MCP.into(), authorized("env-one"), Some(&first));
    let sign_in = replacement.sign_in.clone();
    config.save(&profile, Some(replacement)).unwrap();
    assert!(config.selected(&profile, &first.sign_in).is_err());
    assert!(config.selected(&profile, &sign_in).is_ok());
}
