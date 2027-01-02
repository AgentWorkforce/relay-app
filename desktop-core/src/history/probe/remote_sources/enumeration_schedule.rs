use super::*;

/// Whether listing is due for `host`: the interval passed, or a connector
/// the last listing could not use because Claude Code was not signed in
/// (with or without Claude's desktop app installed) or its folder was not
/// shared can be used now. A person who signs in, or shares the folder,
/// then sees their cloud sessions on the next pass instead of after the
/// interval. An expired or unreadable login can still look usable before
/// it is read, so it is retried early only once Claude Code's login (its
/// file or Keychain item) changed after that listing, as signing in again
/// does. A previous Keychain refusal is retried early only after a quiet
/// read now succeeds.
/// A listing another version recorded is due at once: its reasons may not
/// be this version's, and an update should not wait out its interval.
pub(super) fn due_for(host: &Host, db: &Path) -> bool {
    normal_due_for(host, db) || display_inventory::display_due_for(host, db, now_ms())
}
pub(super) fn normal_due_for(host: &Host, db: &Path) -> bool {
    due(db)
        || !listed_by_this_version(db)
        || last_enumeration(db).connectors.iter().any(|connector| {
            if claude_login_changed_since_failure(host, connector) {
                return true;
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

/// A changed login retries only a failure that named that login unusable.
/// Metadata alone is sufficient; this never reads or prompts for credentials.
pub(super) fn claude_login_changed_since_failure(host: &Host, row: &ConnectorReport) -> bool {
    row.connector == CLAUDE_WEB_CONNECTOR
        && matches!(
            row.reason.as_deref(),
            Some(claude_cloud::EXPIRED | claude_cloud::UNREADABLE)
        )
        && login_changed_since(host, row.at_ms)
}

/// Whether Claude Code's login changed after `at_ms`: its credentials file
/// or its Keychain item was written since, judged by modification times
/// alone (nothing is read, so nothing prompts).
fn login_changed_since(host: &Host, at_ms: i64) -> bool {
    let file_ms = std::fs::metadata(claude_cloud::credentials_path(host.home))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| i64::try_from(since.as_millis()).ok());
    [file_ms, host.keychain.source().modified_ms()]
        .into_iter()
        .flatten()
        .any(|changed| changed > at_ms)
}

/// Whether the last listing was recorded by this version.
fn listed_by_this_version(db: &Path) -> bool {
    last_enumeration(db).version.as_deref() == Some(agent_relay_node::VERSION)
}
