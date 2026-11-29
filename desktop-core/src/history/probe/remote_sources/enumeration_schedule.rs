use super::*;

/// Whether listing is due for `host`: the interval passed, or a connector
/// the last listing could not use because Claude Code was not signed in
/// (with or without Claude's desktop app installed) or its folder was not
/// shared can be used now. A person who signs in, or shares the folder,
/// then sees their cloud sessions on the next pass instead of after the
/// interval. An expired or unreadable login can still look usable before
/// it is read, so it is retried early only once Claude Code's login (its
/// file or Keychain item) changed after that listing, as signing in again
/// does, and what it holds now no longer fails for the same reason: Claude
/// Code also rewrites the item without renewing the login, and such a
/// rewrite is not a reason to list. A previous Keychain refusal is retried early only after a quiet
/// read now succeeds.
/// A listing another version recorded is due at once: its reasons may not
/// be this version's, and an update should not wait out its interval.
pub(super) fn due_for(host: &Host, db: &Path) -> bool {
    due(db)
        || !listed_by_this_version(db)
        || last_enumeration(db).connectors.iter().any(|connector| {
            if connector.connector == CLAUDE_WEB_CONNECTOR
                && matches!(
                    connector.reason.as_deref(),
                    Some(claude_cloud::EXPIRED | claude_cloud::UNREADABLE)
                )
            {
                let reason = connector.reason.as_deref().unwrap_or_default();
                return login_changed_since(host, connector.at_ms, reason);
            }
            if connector.state != "unavailable" {
                return false;
            }
            // The reason first: one that can never retry early (an expired
            // or unreadable login) costs no sign-in or config check.
            let ready = || reach(host, &connector.connector) == Reach::Ready;
            match connector.reason.as_deref() {
                Some(
                    claude_cloud::NOT_SIGNED_IN
                    | claude_cloud::DESKTOP_APP_NOT_ENOUGH
                    | claude_cloud::FOLDER_NOT_SHARED,
                ) => ready(),
                Some(reason)
                    if connector.connector == CLAUDE_WEB_CONNECTOR
                        && claude_cloud::keychain_not_ready(reason)
                        && ready() =>
                {
                    match claude_cloud::choose(host.home, host.keychain.source(), now_ms()) {
                        claude_cloud::Login::File => true,
                        claude_cloud::Login::Keychain => host.keychain.access_recovered(),
                        _ => false,
                    }
                }
                _ => false,
            }
        })
}

/// Whether Claude Code's login changed after `at_ms`: its credentials file
/// or its Keychain item was written since, and the login it holds now does
/// not fail for `reason` as it did then. Modification times are looked at
/// first, so nothing is read until one changed, and then quietly.
fn login_changed_since(host: &Host, at_ms: i64, reason: &str) -> bool {
    let file_ms = std::fs::metadata(claude_cloud::credentials_path(host.home))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| i64::try_from(since.as_millis()).ok());
    let item_ms = host.keychain.source().modified_ms();
    let written = [file_ms, item_ms]
        .into_iter()
        .flatten()
        .any(|changed| changed > at_ms);
    written
        && host
            .keychain
            .rewrite_matters((file_ms, item_ms), reason, || {
                claude_cloud::current(host.home, &host.keychain, now_ms())
            })
}

/// Whether the last listing was recorded by this version.
fn listed_by_this_version(db: &Path) -> bool {
    last_enumeration(db).version.as_deref() == Some(agent_relay_node::VERSION)
}

/// Whether the person shares Claude Code's own `~/.claude` folder — the
/// login `claude-web` lists cloud sessions with. A folder turned off in
/// Settings keeps that account's cloud sessions off the relay too.
pub(super) fn claude_login_shared(home: &Path) -> bool {
    let env = |key: &str| std::env::var(key).ok();
    claude_dirs::cloud_sessions_shared(&env, home)
}
