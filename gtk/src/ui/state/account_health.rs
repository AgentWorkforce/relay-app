//! Shared authentication health presentation and refresh handling.

use super::*;

/// The sidebar header's and account dot's connection: label, color, help,
/// and whether all is well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub label: &'static str,
    pub color: Color,
    pub help: String,
    pub healthy: bool,
}

impl State {
    pub fn prepare_account_update(&mut self, next: &AccountStatus) -> AccountStatus {
        let previous = self.account();
        if previous.auth_checked_at != next.auth_checked_at {
            self.account_health_error = None;
        }
        self.release_hidden_waits_on_sign_in(previous.state, next.state);
        previous
    }

    /// Keep quota evidence scoped to the latest account identity. A newly
    /// discovered workspace can keep its view only for the same known person.
    pub fn note_account_identity_change(
        &mut self,
        previous: &AccountStatus,
        before: Option<SignInState>,
    ) -> bool {
        let account = self.account();
        let workspace_changed = previous.workspace_id != account.workspace_id;
        let person_changed = previous.person.as_ref().map(|person| &person.id)
            != account.person.as_ref().map(|person| &person.id);
        if workspace_changed
            || person_changed
            || (account.state == SignInState::SignedOut && before != Some(SignInState::SignedOut))
        {
            self.checking_account_health = false;
            self.account_health_error = None;
            self.relaycast_upgrade = None;
            self.last_relaycast_upgrade_at = None;
            self.request_identity_revision = self.request_identity_revision.wrapping_add(1);
            self.request_identity_started_at_ms =
                chrono::Utc::now().timestamp_millis().max(0) as u64;
        }
        let unchanged_known_person = previous.person.is_some() && !person_changed;
        person_changed
            || (workspace_changed && (previous.workspace_id.is_some() || !unchanged_known_person))
    }

    /// A health response can precede the snapshot that announces an account
    /// switch. The event stream owns identity and all sign-in transitions.
    pub(in crate::ui) fn apply_account_health(&mut self, report: AccountStatus) {
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        let current = &mut snapshot.account;
        if current.site_url != report.site_url
            || current.workspace_id != report.workspace_id
            || current.person.as_ref().map(|person| &person.id)
                != report.person.as_ref().map(|person| &person.id)
        {
            return;
        }
        current.auth_health = report.auth_health;
        current.auth_error = report.auth_error;
        current.auth_checked_at = report.auth_checked_at;
    }
}

/// Why this computer is not in the account's workspace, in the same words
/// on every platform.
pub fn workspace_unavailable_detail(error: Option<&str>) -> String {
    match error.map(str::trim).filter(|error| !error.is_empty()) {
        Some(error) => format!("This computer couldn’t join your Agent Relay workspace: {error}"),
        None => "This computer couldn’t join your Agent Relay workspace.".into(),
    }
}

/// Shared account health wording for the header and Account settings.
pub fn account_health(account: &AccountStatus) -> (&'static str, String, bool) {
    let (label, detail, healthy) = match account.auth_health.as_deref() {
        Some("ready") => (
            "Connected",
            "Account and workspace access verified. Sign-in is checked automatically.",
            true,
        ),
        Some("sign_in_required") => (
            "Sign in required",
            "Sign in again to restore account and workspace access.",
            false,
        ),
        Some("offline") => (
            "Cannot verify sign-in",
            "Cannot reach Agent Relay. Sign-in will be checked again automatically.",
            false,
        ),
        Some("workspace_unavailable") => (
            "Workspace not available",
            "This computer couldn’t join your Agent Relay workspace.",
            false,
        ),
        _ => (
            "Checking sign-in",
            "Checking your account and workspace access.",
            false,
        ),
    };
    (
        label,
        if account.auth_health.as_deref() == Some("workspace_unavailable") {
            workspace_unavailable_detail(account.auth_error.as_deref())
        } else if matches!(
            account.auth_health.as_deref(),
            Some("sign_in_required" | "offline")
        ) {
            account
                .auth_error
                .clone()
                .unwrap_or_else(|| detail.to_string())
        } else {
            detail.to_string()
        },
        healthy,
    )
}

#[cfg(test)]
mod account_health_tests {
    use super::*;

    #[test]
    fn only_verified_authentication_is_healthy() {
        let mut account = AccountStatus::default();
        assert_eq!(account_health(&account).0, "Checking sign-in");
        assert!(!account_health(&account).2);
        account.auth_health = Some("ready".into());
        assert_eq!(account_health(&account).0, "Connected");
        assert!(account_health(&account).2);
        account.auth_health = Some("sign_in_required".into());
        assert_eq!(account_health(&account).0, "Sign in required");
        assert!(!account_health(&account).2);
        account.auth_health = Some("offline".into());
        account.auth_error = Some("Network unavailable".into());
        assert_eq!(account_health(&account).1, "Network unavailable");
        assert!(!account_health(&account).2);
        account.auth_health = Some("workspace_unavailable".into());
        account.auth_error = Some("No workspace key".into());
        assert_eq!(account_health(&account).0, "Workspace not available");
        assert_eq!(
            account_health(&account).1,
            "This computer couldn’t join your Agent Relay workspace: No workspace key"
        );
        assert!(!account_health(&account).2);
        account.auth_health = Some("future_state".into());
        assert!(!account_health(&account).2);
    }
}
