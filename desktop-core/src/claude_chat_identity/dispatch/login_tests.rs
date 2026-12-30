use super::*;
use crate::history::probe::remote_sources::{
    claude_cloud::{Keychain, KeychainSource},
    tests::{EnvGuard, ENV_LOCK},
};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: i64 = 1_000;
const CURRENT: &[u8] =
    br#"{"claudeAiOauth":{"accessToken":"current-keychain","expiresAt":2000}}"#;

struct Source {
    bytes: Option<Vec<u8>>,
    reads: AtomicUsize,
}

impl KeychainSource for Source {
    fn present(&self) -> bool {
        true
    }

    fn read(&self, interactive: bool) -> Result<Vec<u8>, crate::claude_keychain::ReadError> {
        assert!(!interactive, "native calls never request Keychain UI");
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.bytes
            .clone()
            .ok_or_else(crate::claude_keychain::ReadError::unknown)
    }
}

fn source(bytes: Option<&[u8]>) -> (Arc<Source>, Keychain) {
    let source = Arc::new(Source {
        bytes: bytes.map(Vec::from),
        reads: AtomicUsize::new(0),
    });
    let keychain = Keychain::new(source.clone());
    (source, keychain)
}

fn file(home: &std::path::Path, bytes: &[u8]) -> std::path::PathBuf {
    let path = home.join(".claude/.credentials.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn empty_or_expired_file_uses_the_same_current_login_as_history() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EnvGuard::remove("RELAYHISTORY_CLAUDE_CREDENTIALS");
    for old in [
        br#"{"claudeAiOauth":{"accessToken":"","refreshToken":"","expiresAt":0}}"#.as_slice(),
        br#"{"claudeAiOauth":{"accessToken":"expired-file","expiresAt":1000}}"#.as_slice(),
    ] {
        let home = tempfile::tempdir().unwrap();
        let path = file(home.path(), old);
        let (source, keychain) = source(Some(CURRENT));
        let selected = selected_login(home.path(), &keychain, NOW).unwrap();
        let expected = crate::subscription_usage::parse_claude_login(CURRENT, NOW).unwrap();
        assert_eq!(selected, expected);
        assert_eq!(source.reads.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(path).unwrap(), old, "no credential rewrite");
    }
}

#[test]
fn current_file_stays_selected_without_reading_a_different_keychain_login() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EnvGuard::remove("RELAYHISTORY_CLAUDE_CREDENTIALS");
    let home = tempfile::tempdir().unwrap();
    let bytes = br#"{"claudeAiOauth":{"accessToken":"selected-file","expiresAt":2000}}"#;
    file(home.path(), bytes);
    let (source, keychain) = source(Some(CURRENT));
    assert_eq!(
        selected_login(home.path(), &keychain, NOW).unwrap(),
        crate::subscription_usage::parse_claude_login(bytes, NOW).unwrap()
    );
    assert_eq!(source.reads.load(Ordering::SeqCst), 0);
}

#[test]
fn explicit_expired_file_never_falls_back_to_keychain() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let home = tempfile::tempdir().unwrap();
    let path = file(
        home.path(),
        br#"{"claudeAiOauth":{"accessToken":"explicit","expiresAt":1000}}"#,
    );
    let _env = EnvGuard::set("RELAYHISTORY_CLAUDE_CREDENTIALS", &path);
    let (source, keychain) = source(Some(CURRENT));
    assert!(selected_login(home.path(), &keychain, NOW).is_none());
    assert_eq!(source.reads.load(Ordering::SeqCst), 0);
}

#[test]
fn selected_source_parse_or_read_failure_never_switches_logins() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EnvGuard::remove("RELAYHISTORY_CLAUDE_CREDENTIALS");
    let home = tempfile::tempdir().unwrap();
    // History recognizes this as a file token, but native verification needs
    // an expiry too. Parsing cannot silently switch to the current Keychain.
    file(home.path(), br#"{"claudeAiOauth":{"accessToken":"no-expiry"}}"#);
    let (source, keychain) = source(Some(CURRENT));
    assert!(selected_login(home.path(), &keychain, NOW).is_none());
    assert_eq!(source.reads.load(Ordering::SeqCst), 0);

    for bytes in [None, Some(b"invalid".as_slice())] {
        let home = tempfile::tempdir().unwrap();
        let (source, keychain) = self::source(bytes);
        assert!(selected_login(home.path(), &keychain, NOW).is_none());
        assert_eq!(source.reads.load(Ordering::SeqCst), 1);
    }
}
