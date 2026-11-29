//! Whether Claude Code can use its login without macOS asking anyone.
#[cfg(target_os = "macos")]
use super::*;

/// Whether Claude Code, run by Agent Relay in the background, can read and
/// rewrite its login without macOS asking the person anything: the login
/// keychain is unlocked, and the item, when there is one, lets the
/// `security` tool Claude Code uses read it ([`fallback_permitted`]). Looks
/// at the lock state and the access list only, with user interaction turned
/// off, so it never prompts; anything it cannot establish is no.
#[cfg(target_os = "macos")]
pub fn quiet_for_claude_code() -> bool {
    let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(account) = account() else {
        return false;
    };
    let Some(keychain) = login_keychain().and_then(|path| SecKeychain::open(path).ok()) else {
        return false;
    };
    let unlocked = acl::keychain_status(&keychain).is_some_and(keychain_unlocked);
    unlocked
        && (!present()
            || item_acls(&account, &keychain).is_some_and(|acls| fallback_permitted(&acls)))
}

/// `kSecUnlockStateStatus`: the keychain's status flags say it is unlocked.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const UNLOCK_STATE_STATUS: u32 = 0x1;

/// Whether `SecKeychainGetStatus` flags say the keychain is unlocked. A
/// readable but locked keychain (0x2) is not.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn keychain_unlocked(status_flags: u32) -> bool {
    status_flags & UNLOCK_STATE_STATUS != 0
}
