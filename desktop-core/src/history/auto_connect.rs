//! Auto-connect: whether a session joins the relay by itself is the core's
//! `auto_activate` setting's alone, apart from what uploads (Upload policy).
//! Joining the relay by hand no longer asks the session to upload either.
//!
//! Earlier cores let Upload policy decide which sessions joined by
//! themselves, and asked every session a person put on the relay to upload.
//! So that nobody's join or upload set changes on upgrade, the first start
//! of this build decides once, in `auto-connect.json` beside the core's own
//! store:
//! - an install upgraded from such a core (the core's store already exists)
//!   keeps following Upload policy for joining by itself until the person
//!   first sets `auto_activate` (on or off) in `settings.set`; agents'
//!   changes do not count. A fresh install never follows it.
//! - a session a person put on the relay before that start, and not yet
//!   uploaded or excluded, is still asked to upload once, as the earlier core
//!   would have on its next pass. A later join by hand is not.
//!
//! The `auto_activate` value itself is never rewritten here.

use crate::contract::account::AutoConnect as Status;
use agent_relay_node::relay::app_store::STORE_FILE;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The decision, in the app data directory.
pub const FILE: &str = "auto-connect.json";
/// The setting that decides whether sessions join by themselves.
pub const SETTING: &str = "auto_activate";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    /// Upload policy still decides which sessions join by themselves.
    follows_upload_policy: bool,
    /// When this build first started (RFC 3339): a registration made by
    /// hand before it is still asked to upload once. Empty: none is.
    since: String,
}

/// The saved decision. The default follows nothing and has no earlier
/// registrations: a fresh install's.
#[derive(Debug, Default)]
pub struct AutoConnect {
    path: Option<PathBuf>,
    saved: Mutex<Saved>,
    /// The decision in effect is not saved yet (the first start's, or the
    /// person's choice): this process keeps it, and every pass tries to
    /// save it again ([`AutoConnect::save_pending`]). Until one succeeds, a
    /// restart decides afresh.
    unsaved: std::sync::atomic::AtomicBool,
    /// Why it was not saved has been said, once until it is saved.
    warned: std::sync::atomic::AtomicBool,
}

impl AutoConnect {
    /// The decision saved in `app_data_dir`, made and saved now when there
    /// is none. Called before the core opens its store, so the store's
    /// presence tells an upgrade from a fresh install. A decision that
    /// cannot be read is made again, which errs to the earlier behaviour.
    /// One that cannot be saved is saved by a later pass, before the
    /// store the core is about to create could make a restart read a fresh
    /// install as an upgrade.
    pub fn open(app_data_dir: &Path) -> AutoConnect {
        let path = app_data_dir.join(FILE);
        let read = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok());
        let (saved, unsaved) = match read {
            Some(saved) => (saved, false),
            None => {
                let saved = Saved {
                    follows_upload_policy: app_data_dir.join(STORE_FILE).exists(),
                    // Seconds, as registrations record theirs.
                    since: chrono::Utc::now()
                        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                };
                let unsaved = save(&path, &saved).is_err();
                (saved, unsaved)
            }
        };
        AutoConnect {
            path: Some(path),
            saved: Mutex::new(saved),
            unsaved: unsaved.into(),
            warned: Default::default(),
        }
    }

    /// An install upgraded at `since`, saved nowhere.
    #[cfg(test)]
    pub fn upgraded(since: &str) -> AutoConnect {
        AutoConnect {
            path: None,
            saved: Mutex::new(Saved {
                follows_upload_policy: true,
                since: since.into(),
            }),
            unsaved: Default::default(),
            warned: Default::default(),
        }
    }

    fn read(&self) -> Saved {
        self.saved.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Upload policy still decides which sessions join by themselves.
    pub fn follows_upload_policy(&self) -> bool {
        self.read().follows_upload_policy
    }

    /// What `uploader.status` reports.
    pub fn status(&self) -> Status {
        Status {
            follows_upload_policy: self.follows_upload_policy(),
        }
    }

    /// Whether a registration made at `registered_at` predates this build,
    /// so joining by hand still asks it to upload once.
    pub fn registered_before(&self, registered_at: &str) -> bool {
        let since = self.read().since;
        let time = |text: &str| chrono::DateTime::parse_from_rfc3339(text).ok();
        matches!((time(registered_at), time(&since)), (Some(at), Some(since)) if at < since)
    }

    /// The person changed `changes` through `settings.set`: a choice of
    /// `auto_activate` makes joining independent of Upload policy for good.
    pub fn person_changed(&self, changes: &Map<String, Value>) {
        if !changes.contains_key(SETTING) {
            return;
        }
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        if saved.follows_upload_policy {
            saved.follows_upload_policy = false;
            self.unsaved
                .store(true, std::sync::atomic::Ordering::SeqCst);
            drop(saved);
            // Said, if it fails, by the next pass ([`AutoConnect::save_pending`]).
            if let Some(path) = &self.path {
                if save(path, &self.read()).is_ok() {
                    self.unsaved
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
    }

    /// Saves the decision in effect if it is not saved yet, and says why it
    /// could not be, once until it is. This process keeps it either way.
    pub fn save_pending(&self) -> Option<String> {
        use std::sync::atomic::Ordering;
        let path = self.path.as_ref()?;
        if !self.unsaved.load(Ordering::SeqCst) {
            return None;
        }
        match save(path, &self.read()) {
            Ok(()) => {
                self.unsaved.store(false, Ordering::SeqCst);
                self.warned.store(false, Ordering::SeqCst);
                None
            }
            // Said once, not on every pass that tries again.
            Err(_) if self.warned.swap(true, Ordering::SeqCst) => None,
            Err(error) => {
                let why = format!(
                    "Could not save the Auto-connect choice to {}; trying again: {error}",
                    path.display()
                );
                eprintln!("[auto-connect] {why}");
                Some(why)
            }
        }
    }
}

/// Saves `saved` whole or not at all.
fn save(path: &Path, saved: &Saved) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let staged = path.with_extension("json.tmp");
    std::fs::create_dir_all(parent)?;
    std::fs::write(&staged, serde_json::to_vec(saved)?)?;
    std::fs::rename(&staged, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(dir: &Path) -> Saved {
        serde_json::from_slice(&std::fs::read(dir.join(FILE)).unwrap()).unwrap()
    }

    #[test]
    fn a_fresh_install_joins_apart_from_uploads() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("app-data");
        let fresh = AutoConnect::open(&dir);
        assert!(!fresh.follows_upload_policy());
        assert_eq!(
            fresh.status(),
            Status {
                follows_upload_policy: false
            }
        );
        assert!(!saved(&dir).follows_upload_policy);
        // Nothing a person registers after the first start uploads by joining.
        assert!(!fresh.registered_before("2999-01-01T00:00:00Z"));
    }

    #[test]
    fn an_upgrade_keeps_following_uploads_until_the_person_chooses() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(dir.join(STORE_FILE), b"{}").unwrap();
        let upgraded = AutoConnect::open(dir);
        assert!(upgraded.follows_upload_policy());
        assert!(upgraded.registered_before("2026-01-01T00:00:00Z"));
        assert!(!upgraded.registered_before("2999-01-01T00:00:00Z"));
        assert!(!upgraded.registered_before("not a time"));
        // Saved: the next start reads it rather than deciding again, and the
        // store's presence then no longer matters.
        let since = saved(dir).since;
        // Whole seconds, as registrations record theirs: one made in the
        // same second as this start is not taken as made before it.
        assert!(since.ends_with('Z') && !since.contains('.'), "{since}");
        assert!(!upgraded.registered_before(&since));
        assert!(AutoConnect::open(dir).follows_upload_policy());
        assert_eq!(saved(dir).since, since);

        // Other settings change nothing.
        let change = |key: &str, value: Value| Map::from_iter([(key.to_string(), value)]);
        upgraded.person_changed(&change("pi_auto_activate", Value::Bool(true)));
        assert!(upgraded.follows_upload_policy());
        // Any explicit choice, even the value it already had, ends it.
        upgraded.person_changed(&change(SETTING, Value::Bool(true)));
        assert!(!upgraded.follows_upload_policy());
        assert!(!AutoConnect::open(dir).follows_upload_policy());
        assert_eq!(
            saved(dir).since,
            since,
            "earlier registrations keep their place"
        );
    }

    #[test]
    fn an_unreadable_decision_is_made_again_toward_the_earlier_behaviour() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(dir.join(STORE_FILE), b"{}").unwrap();
        std::fs::write(dir.join(FILE), b"not json").unwrap();
        assert!(AutoConnect::open(dir).follows_upload_policy());
        assert!(saved(dir).follows_upload_policy);
    }

    /// A choice that cannot be saved still holds in this process, and a
    /// later pass saves it, after which a restart keeps it too.
    #[test]
    fn an_unsaved_choice_is_saved_by_a_later_pass() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::write(dir.join(STORE_FILE), b"{}").unwrap();
        let upgraded = AutoConnect::open(dir);
        // Nothing can be staged beside the decision.
        std::fs::create_dir(dir.join("auto-connect.json.tmp")).unwrap();
        upgraded.person_changed(&Map::from_iter([(SETTING.into(), Value::Bool(true))]));
        assert!(!upgraded.follows_upload_policy());
        assert!(saved(dir).follows_upload_policy, "not saved yet");
        assert!(upgraded
            .save_pending()
            .unwrap()
            .starts_with("Could not save"));
        // Later passes keep trying without saying it again.
        assert_eq!(upgraded.save_pending(), None);
        assert!(saved(dir).follows_upload_policy, "still not saved");
        std::fs::remove_dir(dir.join("auto-connect.json.tmp")).unwrap();
        assert_eq!(upgraded.save_pending(), None);
        assert!(!saved(dir).follows_upload_policy);
        assert!(!AutoConnect::open(dir).follows_upload_policy());
        assert_eq!(upgraded.save_pending(), None, "nothing left to save");
    }

    /// A fresh install whose first decision cannot be saved keeps it, and a
    /// later pass saves it before the core's new store could make the next
    /// start read the install as an upgrade.
    #[test]
    fn a_fresh_decision_that_cannot_be_saved_is_saved_by_a_later_pass() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        std::fs::create_dir(dir.join("auto-connect.json.tmp")).unwrap();
        let fresh = AutoConnect::open(dir);
        assert!(!fresh.follows_upload_policy());
        assert!(!dir.join(FILE).exists());
        // The core creates its store; the save still fails, and says so once.
        std::fs::write(dir.join(STORE_FILE), b"{}").unwrap();
        assert!(fresh.save_pending().unwrap().starts_with("Could not save"));
        assert_eq!(fresh.save_pending(), None);
        std::fs::remove_dir(dir.join("auto-connect.json.tmp")).unwrap();
        assert_eq!(fresh.save_pending(), None);
        assert!(!saved(dir).follows_upload_policy);
        // A restart reads the saved fresh decision, not the store's presence.
        assert!(!AutoConnect::open(dir).follows_upload_policy());
    }

    #[test]
    fn the_default_is_a_fresh_install_with_nothing_registered_before() {
        let fresh = AutoConnect::default();
        assert!(!fresh.follows_upload_policy());
        assert!(!fresh.registered_before("2000-01-01T00:00:00Z"));
        fresh.person_changed(&Map::from_iter([(SETTING.into(), Value::Bool(false))]));
        assert!(!fresh.follows_upload_policy());
    }
}

#[cfg(test)]
mod contract_tests {
    use crate::contract::account::UploaderStatus;
    use serde_json::{json, Value};

    /// An older core's `uploader.status` has no marker, and a null reads as
    /// absent too: the apps then assume Upload policy decides joining.
    #[test]
    fn the_marker_is_optional_on_the_wire() {
        let mut status =
            serde_json::to_value(crate::history::uploader::status_report(&json!({}))).unwrap();
        assert!(status.get("auto_connect").is_none(), "None is not sent");
        let read =
            |status: &Value| serde_json::from_value::<UploaderStatus>(status.clone()).unwrap();
        assert_eq!(read(&status).auto_connect, None);
        status["auto_connect"] = Value::Null;
        assert_eq!(read(&status).auto_connect, None);
        status["auto_connect"] = json!({"follows_upload_policy": true});
        let marker = read(&status).auto_connect.unwrap();
        assert!(marker.follows_upload_policy);
        let mut sent = read(&status);
        sent.auto_connect = Some(super::AutoConnect::default().status());
        assert_eq!(
            serde_json::to_value(sent).unwrap()["auto_connect"],
            json!({"follows_upload_policy": false})
        );
    }
}
