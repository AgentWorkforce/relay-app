//! One weakly owned receiver per Core. Files only on ordinary five-second
//! ticks; secret selection occurs on a new receipt or observed context change.
use super::*;
use std::sync::atomic::Ordering;
#[derive(Default)]
struct Seen {
    receipt: Option<Snapshot>,
    credential: Option<String>,
    hint: Option<String>,
}
struct Active(Weak<Cache>);
impl Drop for Active {
    fn drop(&mut self) {
        if let Some(cache) = self.0.upgrade() {
            cache.busy.store(false, Ordering::SeqCst);
        }
    }
}
fn hint(home: &Path) -> Option<String> {
    use crate::history::probe::remote_sources::claude_cloud;
    // Observe both generations: an expired file can coexist with the selected
    // Keychain login. This reads attributes only, never requests secret access.
    hint_with(home, claude_cloud::system_keychain().source().modified_ms())
}
fn hint_with(home: &Path, keychain_modified: Option<i64>) -> Option<String> {
    use crate::history::probe::remote_sources::claude_cloud;
    let path = claude_cloud::credentials_path(home);
    let file = std::fs::metadata(&path).ok().and_then(|meta| {
        let modified = meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some((path, meta.len(), modified))
    });
    Some(hash(
        &serde_json::to_vec(&(file, keychain_modified, roots(home))).ok()?,
    ))
}
impl Cache {
    pub(crate) fn refresh(self: &Arc<Self>, _scope: Scope, home: PathBuf) {
        if !self.enabled {
            self.clear();
            return;
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        // Owned before spawn so dropping an unpolled task also frees capacity.
        let active = Arc::new(Active(weak.clone()));
        tokio::spawn(async move {
            // The blocking read also holds this guard: cancellation cannot
            // release single-flight capacity before an in-flight OS read ends.
            let mut seen = Seen::default();
            loop {
                let Some(cache) = weak.upgrade() else { break };
                let home = home.clone();
                let running = active.clone();
                let work = tokio::task::spawn_blocking(move || {
                    let _running = running;
                    let keep = cache.receive(&home, &mut seen);
                    (keep, seen)
                })
                .await;
                match work {
                    Ok((true, next)) => seen = next,
                    _ => break,
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        });
    }
    fn receive(&self, home: &Path, seen: &mut Seen) -> bool {
        let Some(mut scope) = self.state.lock().ok().and_then(|state| state.scope.clone()) else {
            return false;
        };
        let bound = self.routing_env(&scope);
        let Some(env) = bound else {
            self.clear();
            return false;
        };
        if !agent_relay_node::relay::claude_dirs::cloud_sessions_shared(
            &|key| env.get(key).cloned(),
            home,
        ) {
            self.clear();
            return false;
        }
        let config = super::super::delivery_status::read_config(&scope.directory).ok();
        if expected_directory(home, &scope).as_ref() != Some(&scope.directory)
            || !config.is_some_and(|config| {
                config.site_url == scope.site
                    && config.account_id == scope.person
                    && config.workspace_id == scope.workspace
            })
        {
            self.accept(&scope, None, None, None, now());
            return true;
        }
        if read_request(&request_path(&scope))
            .is_none_or(|request| request.scope != scope || request.expires_ms - now() < 60_000)
        {
            if write_request(&scope).is_err() {
                self.accept(&scope, None, None, None, now());
                return true;
            }
        }
        // A new in-progress scan does not invalidate the previous completed
        // receipt. Its original expiry still applies; publication is fenced.
        let value = read::<Snapshot>(&result_path(&scope)).filter(|value| value.scope == scope);
        if value
            .as_ref()
            .is_some_and(|value| value.organization.is_empty())
        {
            self.accept(&scope, None, None, None, now());
            seen.receipt = value;
            return true;
        }
        if value.is_some() && !self.update_context(home, &mut scope, seen, &value) {
            return true;
        }
        let collector = runtime(&scope.directory);
        self.accept(
            &scope,
            value.clone(),
            collector.as_deref(),
            seen.credential.as_deref(),
            now(),
        );
        seen.receipt = value;
        true
    }
    fn routing_env(&self, scope: &Scope) -> Option<std::collections::BTreeMap<String, String>> {
        // Never retain Core across disk/Keychain work.
        self.core
            .lock()
            .ok()
            .and_then(|core| core.as_ref().and_then(Weak::upgrade))
            .and_then(|core| {
                let current = core.plugins.cloud.account().is_some_and(|account| {
                    account.site_url == scope.site
                        && account.workspace_id == scope.workspace
                        && account.user_id.as_deref() == Some(scope.person.as_str())
                }) && core.plugins.cloud.identity_sync_generation() == scope.epoch
                    && core.plugins.cloud.may_sync_identities();
                current.then(|| {
                    [
                        "AGENT_RELAY_HOME",
                        "CLAUDE_CONFIG_DIR",
                        agent_relay_node::relay::claude_dirs::DIRS_ENV,
                    ]
                    .into_iter()
                    .filter_map(|key| {
                        core.config
                            .env
                            .get(key)
                            .cloned()
                            .map(|value| (key.to_string(), value))
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
                })
            })
    }
    fn observe_hint(&self, scope: &mut Scope, seen: &mut Seen, current: Option<String>) -> bool {
        if seen.hint.is_none() || current == seen.hint {
            return false;
        }
        // Revoke before any potentially blocked secret read, and require a
        // newly validated receipt from this request incarnation.
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.scope.as_ref() != Some(scope) {
            return true;
        }
        {
            scope.incarnation = format!(
                "{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            state.scope = Some(scope.clone());
            state.accepted = None;
        }
        drop(state);
        let _ = write_request(scope);
        seen.receipt = None;
        seen.credential = None;
        seen.hint = current;
        true
    }
    fn update_context(
        &self,
        home: &Path,
        scope: &mut Scope,
        seen: &mut Seen,
        value: &Option<Snapshot>,
    ) -> bool {
        let current = hint(home);
        if self.observe_hint(scope, seen, current.clone()) {
            return false;
        }
        if seen.receipt.as_ref() != value.as_ref() || current != seen.hint {
            seen.credential = context(home);
        }
        seen.hint = current;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expired_static_file_does_not_mask_keychain_rotation_or_retain_old_projection() {
        let _lock = crate::history::TEST_ENV_LOCK.lock().unwrap();
        let (home, current, old) = super::super::tests::receipt_fixture();
        let _restore = super::super::tests::Restore(old);
        let key = crate::history::probe::remote_sources::claude_cloud::CREDENTIALS_ENV;
        let path = std::env::var_os(key).unwrap();
        std::fs::write(
            path,
            br#"{"claudeAiOauth":{"accessToken":"expired","expiresAt":1}}"#,
        )
        .unwrap();
        let first = hint_with(home.path(), Some(100));
        let rotated = hint_with(home.path(), Some(200));
        assert_ne!(first, rotated);
        let cache = Cache::default();
        let mut active = cache.scoped(current);
        let receipt = super::super::tests::snapshot(&active, now());
        cache.accept(
            &active,
            Some(receipt.clone()),
            Some("collector-a"),
            Some("login-a"),
            now(),
        );
        let former = active.clone();
        let mut seen = Seen {
            hint: first.clone(),
            receipt: Some(receipt),
            credential: Some("login-a".into()),
        };
        assert!(!cache.observe_hint(&mut active, &mut seen, first));
        assert!(cache.state.lock().unwrap().accepted.is_some());
        assert!(cache.observe_hint(&mut active, &mut seen, rotated));
        assert_ne!(active.incarnation, former.incarnation);
        assert!(cache.state.lock().unwrap().accepted.is_none());
        assert!(seen.credential.is_none());
        assert_eq!(request_scope(&request_path(&active)), Some(active));
    }
}
