//! Account status publication and its display-cache scope lifecycle.
use super::*;
impl Account {
    /// `status.account`.
    pub fn status(&self) -> AccountStatus {
        self.core()
            .map(|core| core.status().account)
            .unwrap_or_default()
    }

    pub(super) fn update(&self, change: impl FnOnce(&mut AccountStatus)) -> AccountStatus {
        let Some(core) = self.core() else {
            return AccountStatus::default();
        };
        let before = core.plugins.cloud.account();
        let result = core
            .hub
            .update(|status| change(&mut status.account))
            .account;
        if core.plugins.cloud.account() != before {
            if let Some(display) = self.chat_display.get() {
                display.clear();
            }
        }
        result
    }
}

impl Account {
    pub(super) fn refresh_chat_display(&self, status: &Value) {
        let Some(cache) = self.chat_display.get() else {
            return;
        };
        let Some(core) = self.core() else {
            cache.clear();
            return;
        };
        let Some(account) = core.plugins.cloud.account() else {
            cache.clear();
            return;
        };
        let Some(person) = account.user_id else {
            cache.clear();
            return;
        };
        let Some(directory) = status["directory"].as_str().map(PathBuf::from) else {
            cache.clear();
            return;
        };
        if !core.plugins.cloud.may_sync_identities() || status["running"] != true {
            cache.clear();
            return;
        }
        let scope = cache.scoped(crate::history::claude_chat_display::Scope {
            site: account.site_url,
            person,
            workspace: account.workspace_id,
            consumer: String::new(),
            directory,
            epoch: core.plugins.cloud.identity_sync_generation(),
            incarnation: String::new(),
        });
        cache.refresh(scope, core.config.home.clone());
    }
}

impl Account {
    /// Ties the account to the core it serves; called once, by the core.
    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
        let display = crate::history::claude_chat_display::for_config(core.config());
        display.attach(core);
        let _ = self.chat_display.set(display);
        self.service_callers.attach(core);
        self.import_legacy_session(core);
    }

    /// Publishes the sign-in event: the account state plus the link to open.
    pub(super) fn announce(&self, status: &AccountStatus) {
        let link = self.attempt.lock().unwrap().link.clone();
        self.publish(status, link);
    }

    pub(super) fn publish(&self, status: &AccountStatus, link: Option<SignInLink>) {
        let Some(core) = self.core() else { return };
        core.hub.sign_in(&SignInReport {
            account: status.clone(),
            link: link.unwrap_or_default(),
        });
    }
    pub(super) fn display_settings_changed(&self, changes: &serde_json::Map<String, Value>) {
        self.relay_uploads.auto_connect.person_changed(changes);
        if changes.contains_key(agent_relay_node::relay::claude_dirs::CLOUD_SETTING) {
            if let Some(cache) = self.chat_display.get() {
                cache.clear();
            }
        }
    }
}
