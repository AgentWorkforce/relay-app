//! How the relay and uploads meet.
//!
//! Which sessions join the relay by themselves is the `auto_activate`
//! setting's alone ([`admitted`]), and joining never asks a session to
//! upload: Upload policy alone decides that (`history::auto_connect`, which
//! also keeps an upgraded install's earlier behaviour until the person
//! chooses). A person's own choices still keep a session off the relay:
//! Hide and Upload off (a saved exclusion, never the sharing mode's
//! automatic withhold), and a Cloud-confirmed deletion (the
//! `deleted-uploads.json` journal), which also takes the matching
//! registered sessions off it. Checked whenever the agents change and on
//! every uploader supervision tick. An install a newer probe runs is left
//! alone.

use crate::contract::account::{SharingMode, Target};
use crate::history::delivery_status::{Inclusion, SessionIdentity};
use crate::history::uploader::Uploader;
use agent_relay_node::relay::admission::Admission;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::state::Listing;
use agent_relay_node::relay::store::Target as SessionTarget;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What has been asked for, per attached install.
#[derive(Default)]
pub struct RelayUploads {
    /// Whether Upload policy still decides joining, for an upgraded install.
    pub auto_connect: crate::history::auto_connect::AutoConnect,
    requested: Mutex<(Option<Target>, BTreeSet<String>)>,
    /// The registered sessions the last pass found shared with the
    /// workspace (`shared`): what an agent is doing is published only for
    /// these (`relay::activity`).
    shared: Mutex<BTreeSet<String>>,
    /// One pass at a time.
    running: tokio::sync::Mutex<()>,
    /// The account has looked for this computer's install at least once:
    /// none attached after that means nothing uploads here.
    looked: std::sync::atomic::AtomicBool,
}

/// What the uploader reads for each registered session, by `source:id` key.
pub type Read = BTreeMap<String, Inclusion>;

/// The registered keys the install shares with the workspace: those it
/// uploads. Under sharing `all` that is every one not withheld.
pub fn shared(registered: &BTreeSet<String>, read: &Read) -> BTreeSet<String> {
    registered
        .iter()
        .filter(|key| {
            read.get(*key)
                .is_some_and(|session| session.included && !session.deleted_from_cloud)
        })
        .cloned()
        .collect()
}

/// The keys to include now: registered, selectable, not uploaded, never
/// asked for while on the relay. `requested` keeps only keys still
/// registered.
pub fn pending(
    registered: &BTreeSet<String>,
    mode: SharingMode,
    read: &Read,
    requested: &mut BTreeSet<String>,
) -> Vec<String> {
    requested.retain(|key| registered.contains(key));
    if mode == SharingMode::All {
        return Vec::new();
    }
    registered
        .iter()
        .filter(|key| {
            read.get(*key).is_some_and(|session| {
                session.selectable
                    && !session.included
                    && !session.explicitly_excluded
                    && !session.deleted_from_cloud
            }) && !requested.contains(*key)
        })
        .cloned()
        .collect()
}

/// Which of `targets` may join the relay by themselves: every one but those
/// a person kept off it, whatever Upload policy shares. A person keeps a
/// session off by hiding it or turning its upload off (a saved exclusion,
/// which automatic relay registration must never reverse), or by deleting
/// its upload from Cloud. An upgraded install that still follows Upload
/// policy (`follows`) admits what the sharing policy admits: the sessions
/// the install uploads (under `selected` those a person chose, under `new`
/// those started after setup, under `all` those not withheld), and those
/// the uploader never collects, which are not the policy's to hold back.
pub async fn admitted(
    core: &Core,
    uploader: &Arc<Uploader>,
    uploads: &RelayUploads,
    targets: Vec<SessionTarget>,
) -> Admission {
    let uploader = Some(uploader.clone());
    let looked = uploads.has_looked();
    let workspace = core.store.read(|store| {
        store
            .cloud
            .as_ref()
            .and_then(|cloud| cloud.account_workspace_id.clone())
    });
    let follows = uploads.auto_connect.follows_upload_policy();
    let retained = crate::history::sources::probe_root(core.config());
    admitted_by(uploader, looked, workspace, targets, follows, Some(retained)).await
}

async fn admitted_by(
    uploader: Option<Arc<Uploader>>,
    looked: bool,
    workspace: Option<String>,
    targets: Vec<SessionTarget>,
    follows: bool,
    retained: Option<PathBuf>,
) -> Admission {
    let Some(uploader) = uploader else {
        return Admission::All;
    };
    let (uncollected, collected): (Vec<_>, Vec<_>) = targets
        .into_iter()
        .map(|target| (target.upload_key(), target))
        .partition(|(key, _)| key.is_none());
    let Some(install) = uploader.install() else {
        // Before the account first looks, wait for it: at start no install
        // is attached yet, though its saved exclusions may already keep
        // sessions off.
        if !looked {
            return Admission::Unknown(None);
        }
        // It looked and found none: nothing uploads here. Following
        // uploads (never connected, disconnected or signed out), no session
        // that could upload joins by itself.
        if follows {
            return Admission::Only(uncollected.into_iter().map(|(_, target)| target).collect());
        }
        // Independent, joining is the setting's, but a signed-out or
        // disconnected install keeps its store, and with it the person's
        // Hide and Upload off: those still keep their sessions off.
        return retained_admission(retained, uncollected, collected).await;
    };
    // Another workspace's install does not decide this relay, nor hold its
    // choices: they are that workspace's sessions. With the relay's account
    // workspace unknown, the install here still does.
    if workspace.is_some() && install.target.workspace_id != workspace {
        return Admission::All;
    }
    let Some(directory) = install.directory.map(PathBuf::from) else {
        return Admission::All;
    };
    // A newer build's claim decides only while its process is live.
    let live = directory.clone();
    if tokio::task::spawn_blocking(move || crate::history::delivery_status::newer_build_live(&live))
        .await
        .unwrap_or(install.upgrade_required)
    {
        return Admission::Unknown(None);
    }
    let identities = collected
        .iter()
        .filter_map(|(key, _)| {
            let (source, session_id) = key.as_deref()?.split_once(':')?;
            Some(SessionIdentity {
                source: source.into(),
                session_id: session_id.into(),
            })
        })
        .collect::<Vec<_>>();
    let reader = match uploader.try_history_reader() {
        Ok(reader) => reader,
        // A collector start or a session reset holds history briefly.
        Err(error) if error.data.kind == agent_relay_node::relay::protocol::ErrorKind::Busy => {
            return Admission::Unknown(None)
        }
        Err(error) => return Admission::Unknown(Some(unread(&error.message, follows))),
    };
    let read = tokio::task::spawn_blocking(move || {
        use crate::history::delivery_status::{inclusion, person_excluded};
        let (_, read) = inclusion(&directory, &identities)?;
        // Not following uploads, only a person's own denials keep a
        // session off; the sharing mode's withholds are not theirs.
        let denied = if follows {
            Default::default()
        } else {
            person_excluded(&directory)?
        };
        let denied: Vec<bool> = identities.iter().map(|i| denied.contains(i)).collect();
        anyhow::Ok((read, denied))
    })
    .await;
    drop(reader);
    match read {
        Ok(Ok((read, denied)))
            if read.len() == collected.len() && denied.len() == collected.len() =>
        {
            Admission::Only(
                uncollected
                    .into_iter()
                    .map(|(_, target)| target)
                    .chain(
                        collected
                            .into_iter()
                            .zip(read.into_iter().zip(denied))
                            // A session whose upload Cloud confirmed deleted stays
                            // off, even if the process stopped before its local
                            // exclusion was saved.
                            .filter(|(_, (inclusion, denied))| {
                                !inclusion.deleted_from_cloud
                                    && if follows { inclusion.included } else { !denied }
                            })
                            .map(|((_, target), _)| target),
                    )
                    .collect(),
            )
        }
        Ok(Ok(_)) => Admission::Unknown(Some(unread("the read was incomplete", follows))),
        Ok(Err(error)) => Admission::Unknown(Some(unread(&error.to_string(), follows))),
        Err(error) => Admission::Unknown(Some(unread(&error.to_string(), follows))),
    }
}

/// Every target but those a person excluded in a retained install under
/// `root`. None retained: all. Choices that cannot be read fail closed.
async fn retained_admission(
    root: Option<PathBuf>,
    uncollected: Vec<(Option<String>, SessionTarget)>,
    collected: Vec<(Option<String>, SessionTarget)>,
) -> Admission {
    let Some(root) = root else {
        return Admission::All;
    };
    let excluded = tokio::task::spawn_blocking(move || {
        crate::history::delivery_status::retained_person_excluded(&root)
    })
    .await;
    match excluded {
        Ok(Ok(excluded)) if excluded.is_empty() => Admission::All,
        Ok(Ok(excluded)) => Admission::Only(
            uncollected
                .into_iter()
                .chain(collected.into_iter().filter(|(key, _)| {
                    !key.as_deref()
                        .and_then(|key| key.split_once(':'))
                        .is_some_and(|(source, session_id)| {
                            excluded.contains(&SessionIdentity {
                                source: source.into(),
                                session_id: session_id.into(),
                            })
                        })
                }))
                .map(|(_, target)| target)
                .collect(),
        ),
        Ok(Err(_)) | Err(_) => Admission::Unknown(None),
    }
}

/// Why nothing joins by itself: what could not be read, uploads or the
/// person's choices that keep sessions off the relay.
fn unread(why: &str, follows: bool) -> String {
    let what = if follows {
        "which sessions upload"
    } else {
        "which sessions you kept off the relay"
    };
    format!("Could not read {what}, so no session joins the relay by itself: {why}")
}

/// The upload keys of `registrations`, and of those a person (or the
/// session, asked by its person) put on the relay before this build first
/// started (`auto_connect`), which joining still asks to upload once. An
/// automatically activated one never was; a later join by hand is not.
fn registered_keys<'a>(
    registrations: impl Iterator<Item = &'a agent_relay_node::relay::store::Registration>,
    auto_connect: &crate::history::auto_connect::AutoConnect,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut keys = (BTreeSet::new(), BTreeSet::new());
    for r in registrations {
        let Some(key) = r.target.upload_key() else {
            continue;
        };
        if r.auto_activated != Some(true) && auto_connect.registered_before(&r.registered_at) {
            keys.1.insert(key.clone());
        }
        keys.0.insert(key);
    }
    keys
}

/// The registrations of the upload workspace `target` names. Registrations
/// outlive sign-out and retain their original key: only the authenticated
/// upload workspace's own count, and none while it is not signed in.
pub(crate) fn upload_workspace_registrations(
    store: &agent_relay_node::relay::store::Store,
    target: &Target,
) -> Vec<agent_relay_node::relay::store::Registration> {
    let Some(cloud) = store.cloud.as_ref().filter(|cloud| {
        cloud.account_workspace_id.is_some() && cloud.account_workspace_id == target.workspace_id
    }) else {
        return Vec::new();
    };
    store
        .registrations
        .iter()
        .filter(|r| {
            belongs_to_upload_workspace(
                r.workspace_key.as_ref(),
                &r.base_url,
                &cloud.key,
                &cloud.base_url,
            )
        })
        .cloned()
        .collect()
}

fn belongs_to_upload_workspace(
    registered_key: Option<&agent_relay_node::relay::workspace::Secret>,
    registered_origin: &str,
    upload_key: &agent_relay_node::relay::workspace::Secret,
    upload_origin: &str,
) -> bool {
    registered_key == Some(upload_key) && registered_origin == upload_origin
}

impl RelayUploads {
    /// With the Auto-connect decision saved in `app_data_dir`, before the
    /// core opens its store there.
    pub fn new(app_data_dir: &std::path::Path) -> RelayUploads {
        RelayUploads {
            auto_connect: crate::history::auto_connect::AutoConnect::open(app_data_dir),
            ..Default::default()
        }
    }

    /// The account looked for this computer's install (`Account::discover`).
    pub fn looked_for_install(&self) {
        self.looked.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The registered sessions shared with the workspace, as `source:id`
    /// keys, when the last pass looked.
    pub fn has_looked(&self) -> bool {
        self.looked.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn shared(&self) -> BTreeSet<String> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// One pass: includes what `pending` names and says so on `invalidated`.
    pub async fn sync(&self, core: &Core, uploader: &Uploader) {
        // One pass at a time; a pass already running sees the same state.
        let Ok(_one) = self.running.try_lock() else {
            return;
        };
        if let Some(why) = self.auto_connect.save_pending() {
            core.hub
                .activity(agent_relay_node::relay::state::Level::Warning, why);
        }
        let Some(install) = uploader.install() else {
            // Signed out or detached: nothing is shared any more.
            self.shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            return;
        };
        // A newer build's claim suppresses inclusion only while its process
        // is live: a claim left behind by an exited collector must not stop
        // every pass. An install listed without its directory keeps the
        // cached flag.
        let directory = install.directory.clone().map(PathBuf::from);
        let upgrade_live = match directory.clone() {
            Some(directory) => tokio::task::spawn_blocking(move || {
                crate::history::delivery_status::newer_build_live(&directory)
            })
            .await
            .unwrap_or(install.upgrade_required),
            None => install.upgrade_required,
        };
        if upgrade_live {
            return;
        }
        let target = install.target;
        // `chosen`: the registered keys a person put on the relay before
        // this build, still asked to upload once.
        let (registered, chosen, registrations): (
            BTreeSet<String>,
            BTreeSet<String>,
            Vec<agent_relay_node::relay::store::Registration>,
        ) = core.store.read(|store| {
            let registrations = upload_workspace_registrations(store, &target);
            let (registered, chosen) = registered_keys(registrations.iter(), &self.auto_connect);
            (registered, chosen, registrations)
        });
        {
            let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
            if requested.0.as_ref() != Some(&target) {
                *requested = (Some(target.clone()), BTreeSet::new());
            }
            if registered.is_empty() {
                requested.1.clear();
                self.shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clear();
                return;
            }
        }
        let Some(directory) = directory else {
            return;
        };
        // Only the registered sessions are read, in process: a few indexed
        // lookups, never the listing.
        let sessions: Vec<(String, SessionIdentity)> = registered
            .iter()
            .filter_map(|key| {
                let (source, session_id) = key.split_once(':')?;
                Some((
                    key.clone(),
                    SessionIdentity {
                        source: source.into(),
                        session_id: session_id.into(),
                    },
                ))
            })
            .collect();
        let Ok(reader) = uploader.try_history_reader() else {
            return;
        };
        let identities = sessions
            .iter()
            .map(|(_, identity)| identity.clone())
            .collect::<Vec<_>>();
        let read = tokio::task::spawn_blocking(move || {
            crate::history::delivery_status::inclusion(&directory, &identities)
        })
        .await;
        drop(reader);
        let Ok(Ok((mode, read))) = read else {
            return;
        };
        if uploader.target().as_ref() != Some(&target) {
            return;
        }
        let read: Read = sessions.into_iter().map(|(key, _)| key).zip(read).collect();
        // Upload Off is an explicit privacy choice. The saved exclusion is
        // authoritative even after this process's requested cache is lost.
        // Only the confirmed Cloud-deletion journal authorizes integration
        // cleanup. A plain exclusion or a missing read never grants it.
        // Manual registrations must leave too, rather than re-upload on restart.
        for registration in registrations {
            let denied = registration
                .target
                .upload_key()
                .and_then(|key| read.get(&key))
                .is_some_and(|session| session.deleted_from_cloud);
            if denied {
                if let Err(error) = core.unregister_upload_excluded(&registration.name).await {
                    core.hub.activity(
                        agent_relay_node::relay::state::Level::Warning,
                        format!(
                            "Uploads are off, but @{} could not leave Agent Relay yet: {}",
                            registration.name, error.message
                        ),
                    );
                }
            }
        }
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = shared(&registered, &read);
        let keys = {
            let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
            if requested.0.as_ref() != Some(&target) {
                return;
            }
            let keys = pending(&chosen, mode, &read, &mut requested.1);
            requested.1.extend(keys.iter().cloned());
            keys
        };
        if keys.is_empty() {
            return;
        }
        if uploader
            .sessions_change_for(&target, true, &keys)
            .await
            .is_ok()
        {
            self.shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(keys.iter().cloned());
            core.hub.invalidated(Listing::Uploader);
        } else {
            // Not asked after all: the next pass tries again.
            let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
            if requested.0.as_ref() == Some(&target) {
                for key in &keys {
                    requested.1.remove(key);
                }
            }
        }
    }
}

/// Runs a pass whenever the agents change, for the daemon's life; the
/// supervision tick runs the others.
pub async fn watch(core: Arc<Core>, uploader: Arc<Uploader>, uploads: Arc<RelayUploads>) {
    use agent_relay_node::relay::protocol::Topic;
    let mut events = core.hub.subscribe();
    loop {
        match events.recv().await {
            Ok(event) => {
                // A session's title changed with its row: uploads list it too.
                if event.topic == Topic::Invalidated && event.data["what"] == "sessions" {
                    core.hub
                        .invalidated(agent_relay_node::relay::state::Listing::Uploader);
                }
                if event.topic == Topic::Invalidated
                    && matches!(event.data["what"].as_str(), Some("agents" | "uploader"))
                {
                    uploads.sync(&core, &uploader).await;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                uploads.sync(&core, &uploader).await;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// The session policy beside the uploader: which sessions join the relay
/// by themselves ([`admitted`]), and, as the install shares them, which are
/// asked to join and publish their activity.
pub struct UploaderPolicy {
    pub uploader: Arc<Uploader>,
    pub uploads: Arc<RelayUploads>,
}

impl agent_relay_node::relay::daemon::SessionPolicy for UploaderPolicy {
    fn admitted<'a>(
        &'a self,
        core: &'a Core,
        targets: Vec<SessionTarget>,
    ) -> futures_util::future::BoxFuture<'a, Admission> {
        Box::pin(admitted(core, &self.uploader, &self.uploads, targets))
    }

    fn may_ask_to_join(&self) -> Option<bool> {
        let installed = self
            .uploader
            .install()
            .and_then(|install| install.sharing_mode)
            .map(|mode| mode.as_str().to_string());
        ask_to_join(installed, self.uploader.last_sharing_mode())
    }

    fn publishes_activity(&self, targets: &[SessionTarget]) -> HashSet<SessionTarget> {
        let shared = self.uploads.shared();
        targets
            .iter()
            .filter(|target| target.upload_key().is_some_and(|key| shared.contains(&key)))
            .cloned()
            .collect()
    }

    fn leaving_after_clear(&self, agents: &[String]) -> Option<String> {
        Some(leaving_after_clear(agents))
    }
}

/// Why agents that joined by themselves leave after `/clear`, and how to keep
/// one: the new conversation is not uploaded.
fn leaving_after_clear(agents: &[String]) -> String {
    format!(
        "Conversation cleared: @{} joined the relay by itself, and its new conversation is not uploaded, so it leaves the relay in a few minutes. Turn on Upload session for the new conversation to keep it.",
        agents.join(", @")
    )
}

/// Whether a chat not on the relay may be asked to join: only when the install
/// shares the sessions the person selects. The attached install, updated
/// synchronously when sharing changes, decides first, then the last status the
/// uploader read; with neither the answer is unknown.
fn ask_to_join(installed: Option<String>, last_status: Option<String>) -> Option<bool> {
    installed.or(last_status).map(|mode| mode == "selected")
}

/// How often the uploader's background snapshots are refreshed.
const REFRESH_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Keeps `uploader`'s background snapshots current until the daemon stops.
/// Status refreshes do not queue behind live-agent discovery. The task lives
/// across sign-in and account changes; the uploader rejects late results with
/// the previous attachment and mutation generation. The build that owns the
/// uploader starts it.
pub async fn refresh_snapshots(core: Arc<Core>, uploader: Arc<Uploader>) {
    let mut refreshes = tokio::task::JoinSet::new();
    let mut ticks = tokio::time::interval(REFRESH_EVERY);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = ticks.tick() => {
                let (uploader, core) = (uploader.clone(), core.clone());
                refreshes.spawn(async move {
                    uploader.refresh_background_snapshots_with(&|| core.hub.invalidated(Listing::Uploader)).await
                });
            }
            Some(_) = refreshes.join_next(), if !refreshes.is_empty() => {}
        }
    }
}

#[cfg(test)]
mod auto_connect_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn a_cleared_agent_is_told_why_it_leaves_and_how_to_stay() {
        let line = super::leaving_after_clear(&["reviewer".to_string(), "builder".to_string()]);
        assert!(line.starts_with("Conversation cleared: @reviewer, @builder joined the relay"));
        assert!(line.ends_with("Turn on Upload session for the new conversation to keep it."));
    }

    #[test]
    fn only_selected_sharing_asks_a_chat_to_join() {
        use super::ask_to_join;
        let some = |mode: &str| Some(mode.to_string());
        // The attached install outranks a stale last status.
        assert_eq!(ask_to_join(some("selected"), some("all")), Some(true));
        assert_eq!(ask_to_join(some("all"), some("selected")), Some(false));
        assert_eq!(ask_to_join(some("new"), None), Some(false));
        // With no install, the last status decides.
        assert_eq!(ask_to_join(None, some("selected")), Some(true));
        // Nothing known: no answer, which setup takes as no prompt.
        assert_eq!(ask_to_join(None, None), None);
    }

    #[test]
    fn automatic_uploads_do_not_follow_registrations_into_another_workspace() {
        use agent_relay_node::relay::workspace::Secret;
        let original = Secret::new("rk_live_original");
        let other = Secret::new("rk_live_other");
        assert!(super::belongs_to_upload_workspace(
            Some(&original),
            "https://cast.agentrelay.com",
            &original,
            "https://cast.agentrelay.com"
        ));
        assert!(!super::belongs_to_upload_workspace(
            Some(&original),
            "https://cast.agentrelay.com",
            &other,
            "https://cast.agentrelay.com"
        ));
        assert!(!super::belongs_to_upload_workspace(
            None,
            "https://cast.agentrelay.com",
            &other,
            "https://cast.agentrelay.com"
        ));
        assert!(!super::belongs_to_upload_workspace(
            Some(&original),
            "https://other.example",
            &original,
            "https://cast.agentrelay.com"
        ));
    }

    use super::*;

    fn keys(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    fn read(sessions: &[(&str, bool, bool)]) -> Read {
        sessions
            .iter()
            .map(|(key, selectable, included)| {
                (
                    key.to_string(),
                    Inclusion {
                        selectable: *selectable,
                        included: *included,
                        explicitly_excluded: false,
                        deleted_from_cloud: false,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn includes_registered_sessions_the_uploader_holds_but_does_not_upload() {
        let registered = keys(&["codex:a", "claude:b", "codex:c", "codex:e"]);
        // `codex:c` is not captured yet; `codex:e` is another session's subagent.
        let sessions = read(&[
            ("codex:a", true, false),
            ("claude:b", true, true),
            ("codex:c", false, false),
            ("codex:e", false, false),
        ]);
        let mut requested = BTreeSet::new();
        assert_eq!(
            pending(&registered, SharingMode::New, &sessions, &mut requested),
            vec!["codex:a"]
        );
    }

    #[test]
    fn only_included_registered_sessions_are_shared() {
        let registered = keys(&["codex:a", "claude:b"]);
        let sessions = read(&[("codex:a", true, false), ("claude:b", true, true)]);
        assert_eq!(shared(&registered, &sessions), keys(&["claude:b"]));
        // Under `all`, a session nobody withheld is included before capture.
        let uncaptured = read(&[("codex:a", false, true), ("claude:b", false, true)]);
        assert_eq!(shared(&registered, &uncaptured), registered);
    }

    #[test]
    fn asks_once_until_the_session_leaves_the_relay() {
        let sessions = read(&[("codex:a", true, false)]);
        let mut requested = keys(&["codex:a"]);
        let on = keys(&["codex:a"]);
        assert!(pending(&on, SharingMode::Selected, &sessions, &mut requested).is_empty());
        // Off the relay: forgotten, so returning asks again.
        assert!(pending(
            &BTreeSet::new(),
            SharingMode::Selected,
            &sessions,
            &mut requested
        )
        .is_empty());
        assert!(requested.is_empty());
        assert_eq!(
            pending(&on, SharingMode::Selected, &sessions, &mut requested),
            vec!["codex:a"]
        );
    }

    #[tokio::test]
    async fn the_installs_sharing_decides_which_sessions_join_by_themselves() {
        use crate::history::delivery::{self, SessionIdentity};
        use crate::history::uploader::{Install, ProcessRunner};
        use agent_relay_node::relay::store::SessionKind;
        use std::collections::HashSet;
        let directory = crate::history::delivery_status::status_tests::install(&[
            "codex:chosen",
            "codex:other",
            "codex:local",
        ]);
        let config_path = directory.path().join("config.json");
        let config = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut config: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
            change(&mut config);
            std::fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        };
        let identity = |id: &str| SessionIdentity {
            source: "codex".into(),
            session_id: id.into(),
        };
        let conn = delivery::open_db(&directory.path().join("history.db")).unwrap();
        let read: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
        let job_id = read["job_id"].as_str().unwrap().to_string();
        let target = |id: &str| SessionTarget::new(SessionKind::Codex, id);
        let (chosen, other, local) = (target("chosen"), target("other"), target("local"));
        let uncollected = SessionTarget::new(SessionKind::OpenClaw, "agent");
        let targets = vec![
            chosen.clone(),
            other.clone(),
            local.clone(),
            uncollected.clone(),
        ];
        let workspace = Some("workspace".to_string());

        // Nothing uploads here: the policy has nothing to hold back.
        assert_eq!(
            admitted_by(None, false, workspace.clone(), targets.clone(), true, None).await,
            Admission::All
        );
        let root = tempfile::tempdir().unwrap();
        let uploader = Arc::new(Uploader::new(Arc::new(
            ProcessRunner::new(root.path().join("must-not-run")).with_env("HOME", root.path()),
        )));
        let admitted = |looked: bool, workspace: Option<String>| {
            admitted_by(
                Some(uploader.clone()),
                looked,
                workspace,
                targets.clone(),
                true,
                None,
            )
        };
        // Not attached before the account looked: wait, quietly. Still
        // none once it looked: nothing uploads here, so only what never
        // could upload joins.
        assert_eq!(
            admitted(false, workspace.clone()).await,
            Admission::Unknown(None)
        );
        assert_eq!(
            admitted(true, workspace.clone()).await,
            Admission::Only(HashSet::from([uncollected.clone()]))
        );
        let attach = |workspace_id: &str| {
            uploader.attach(Install::from_json(&serde_json::json!({
                "site_url": "https://agentrelay.com",
                "workspace_id": workspace_id,
                "directory": directory.path().to_str().unwrap(),
            })));
        };
        attach("workspace");

        // `selected`: only the session a person chose; one never chosen,
        // though captured and not withheld, stays local.
        config(&|c| c["sharing_mode"] = "selected".into());
        delivery::adopt_session_job(&conn, &job_id, &[identity("chosen")]).unwrap();
        assert_eq!(
            admitted(true, workspace.clone()).await,
            Admission::Only(HashSet::from([chosen.clone(), uncollected.clone()]))
        );
        // A session someone stopped uploading leaves under any policy.
        delivery::include_job_session(&conn, &job_id, &identity("other")).unwrap();
        delivery::set_session_excluded(&conn, &identity("other"), true).unwrap();
        assert_eq!(
            admitted(true, workspace.clone()).await,
            Admission::Only(HashSet::from([chosen.clone(), uncollected.clone()]))
        );

        // Another workspace's install does not decide this relay; with the
        // relay's workspace unknown, the install here does.
        assert_eq!(
            admitted(true, None).await,
            Admission::Only(HashSet::from([chosen.clone(), uncollected.clone()]))
        );
        attach("other");
        assert_eq!(admitted(true, workspace.clone()).await, Admission::All);
        attach("workspace");
        // Unreadable: nothing new joins, no one leaves, and it says why.
        std::fs::write(&config_path, b"not json").unwrap();
        assert!(matches!(
            admitted(true, workspace).await,
            Admission::Unknown(Some(_))
        ));
        assert!(!Admission::Unknown(None).admits(&chosen));
        assert!(!Admission::Unknown(None).admits(&local));
    }

    /// Joining by hand asks to upload only a registration from before this
    /// build's first start (a pending include the earlier core promised);
    /// an automatic one never, and a fresh install's never.
    #[test]
    fn only_registrations_from_before_the_upgrade_are_asked_to_upload() {
        use crate::history::auto_connect::AutoConnect;
        use agent_relay_node::relay::store::{Registration, SessionKind};
        let registration = |id: &str, automatic: bool, at: &str| {
            let mut r: Registration = serde_json::from_value(serde_json::json!({
                "name": id, "agentID": id, "baseURL": "https://cast.agentrelay.com",
                "target": {"kind": "codex", "id": id}, "title": id,
                "registeredAt": at,
            }))
            .unwrap();
            r.auto_activated = automatic.then_some(true);
            r
        };
        let added = registration("added", false, "2026-10-29T00:00:00Z");
        let automatic = registration("automatic", true, "2026-10-29T00:00:00Z");
        let later = registration("later", false, "2026-12-01T00:00:00Z");
        let all = [&added, &automatic, &later];
        let key = |id| {
            SessionTarget::new(SessionKind::Codex, id)
                .upload_key()
                .unwrap()
        };
        let upgraded = AutoConnect::upgraded("2026-11-01T00:00:00Z");
        let (registered, chosen) = registered_keys(all.into_iter(), &upgraded);
        assert_eq!(
            registered,
            BTreeSet::from([key("added"), key("automatic"), key("later")])
        );
        assert_eq!(chosen, BTreeSet::from([key("added")]));
        // The person's choice of Auto-connect does not drop a promised include.
        upgraded.person_changed(&serde_json::Map::from_iter([(
            "auto_activate".into(),
            serde_json::Value::Bool(true),
        )]));
        assert_eq!(registered_keys(all.into_iter(), &upgraded).1, chosen);
        let fresh = AutoConnect::default();
        assert!(registered_keys(all.into_iter(), &fresh).1.is_empty());
    }

    #[test]
    fn a_manual_upload_off_survives_a_cold_requested_cache() {
        let registered = keys(&["codex:manual"]);
        let sessions = Read::from([(
            "codex:manual".into(),
            Inclusion {
                selectable: true,
                included: false,
                explicitly_excluded: true,
                deleted_from_cloud: true,
            },
        )]);
        // A fresh core knows nothing about the previous process's requests.
        // The durable exclusion alone must prevent an automatic include.
        assert!(pending(
            &registered,
            SharingMode::Selected,
            &sessions,
            &mut BTreeSet::new()
        )
        .is_empty());
        assert!(pending(
            &registered,
            SharingMode::New,
            &sessions,
            &mut BTreeSet::new()
        )
        .is_empty());
    }

    // Uploads live in the session-history delivery store.
    #[tokio::test]
    async fn manual_upload_off_leaves_relay_and_stays_off_after_core_restart() {
        use crate::history::delivery;
        use crate::history::uploader::{Install, ProcessRunner};
        use agent_relay_node::relay::daemon::Config;
        use agent_relay_node::relay::paths::CorePaths;
        use agent_relay_node::relay::store::{CloudWorkspace, Registration, SessionKind};
        use agent_relay_node::relay::workspace::Secret;
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let id = "019a0000-0000-7000-8000-000000000001";
        let key = format!("codex:{id}");
        let directory = crate::history::delivery_status::status_tests::install(&[&key]);
        let config_path = directory.path().join("config.json");
        let mut upload_config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
        upload_config["sharing_mode"] = "selected".into();
        std::fs::write(&config_path, serde_json::to_vec(&upload_config).unwrap()).unwrap();
        let conn = delivery::open_db(&directory.path().join("history.db")).unwrap();
        let identity = delivery::SessionIdentity {
            source: "codex".into(),
            session_id: id.into(),
        };
        let job = upload_config["job_id"].as_str().unwrap();
        delivery::adopt_session_job(&conn, job, std::slice::from_ref(&identity)).unwrap();
        // The completed deletion's durable local consent, independent of this
        // core process or its requested set. Cloud deletion itself is tested
        // by the command and History-service integration fixtures.
        delivery::set_session_excluded(&conn, &identity, true).unwrap();
        delivery::set_job_session(&conn, job, &identity, false).unwrap();
        std::fs::write(
            directory.path().join("deleted-uploads.json"),
            serde_json::to_vec(&BTreeMap::from([(key.clone(), vec![identity.clone()])])).unwrap(),
        )
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte).await.unwrap(), 1);
                request.push(byte[0]);
            }
            assert!(String::from_utf8(request)
                .unwrap()
                .starts_with("DELETE /v1/agents/manual "));
            stream
                .write_all(
                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
        });
        let root = tempfile::tempdir().unwrap();
        let config = Config {
            paths: CorePaths::for_socket(root.path().join("core.sock")).unwrap(),
            home: root.path().into(),
            app_data_dir: root.path().join("app-data"),
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "Test Desk".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let (core, _) = Core::new(config.clone());
        let registration: Registration = serde_json::from_value(serde_json::json!({
            "name":"manual", "agentID":"manual-id", "target":{"kind":"codex","id":id},
            "title":"Manual session", "baseURL":base, "registeredAt":"2026-11-02T00:00:00Z",
            "workspaceKey":"rk_live_test"
        }))
        .unwrap();
        assert_eq!(
            registration.auto_activated, None,
            "the registration is manual"
        );
        core.store
            .update(|store| {
                store.cloud = Some(CloudWorkspace {
                    key: Secret::new("rk_live_test"),
                    base_url: base,
                    account_workspace_id: Some("workspace".into()),
                    ..Default::default()
                });
                assert!(store.add(registration, Secret::new("at_live_test")));
            })
            .unwrap();
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(
            root.path().join("must-not-include"),
        )));
        uploader.attach(Install::from_json(&serde_json::json!({
            "site_url":"https://agentrelay.com", "workspace_id":"workspace",
            "directory":directory.path().to_str().unwrap()
        })));
        tokio::time::timeout(
            Duration::from_secs(5),
            RelayUploads::default().sync(&core, &uploader),
        )
        .await
        .unwrap();
        assert!(core.store.read(|store| store.registrations.is_empty()));
        server.await.unwrap();
        drop(core);
        // A fresh core reloads registrations from disk (none now) and loses
        // its in-memory requests. The saved exclusion outlives the process:
        // its sync, after new local activity, includes nothing again.
        let (restarted, _) = Core::new(config);
        crate::history::delivery::test_evidence(&conn)
            .execute(
                "UPDATE sessions SET last_activity_ms=99 WHERE session_id=?",
                [id],
            )
            .unwrap();
        RelayUploads::default().sync(&restarted, &uploader).await;
        assert!(restarted.store.read(|store| store.registrations.is_empty()));
        assert!(delivery::is_explicitly_excluded(&conn, &identity).unwrap());
        assert!(!delivery::job_session_included(&conn, job, &identity).unwrap());
        assert_eq!(
            SessionTarget::new(SessionKind::Codex, id)
                .upload_key()
                .unwrap(),
            key
        );
    }

    /// Review finding: a session the upload receipt reported erased is off,
    /// but only the person's confirmed Cloud deletion (the deleted-uploads
    /// journal) authorizes removing its registration and integrations. With
    /// the erased mark and no journal, sync removes nothing.
    #[tokio::test]
    async fn an_erased_receipt_alone_never_removes_a_registration() {
        use crate::history::delivery;
        use crate::history::uploader::{Install, ProcessRunner};
        use agent_relay_node::relay::daemon::Config;
        use agent_relay_node::relay::paths::CorePaths;
        use agent_relay_node::relay::store::{CloudWorkspace, Registration};
        use agent_relay_node::relay::workspace::Secret;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        let id = "019a0000-0000-7000-8000-000000000002";
        let key = format!("codex:{id}");
        let directory = crate::history::delivery_status::status_tests::install(&[&key]);
        let config_path = directory.path().join("config.json");
        let mut upload_config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
        upload_config["sharing_mode"] = "selected".into();
        std::fs::write(&config_path, serde_json::to_vec(&upload_config).unwrap()).unwrap();
        let conn = delivery::open_db(&directory.path().join("history.db")).unwrap();
        let identity = delivery::SessionIdentity {
            source: "codex".into(),
            session_id: id.into(),
        };
        let job = upload_config["job_id"].as_str().unwrap();
        delivery::adopt_session_job(&conn, job, std::slice::from_ref(&identity)).unwrap();
        // What settling a receipt that names it erased leaves: off with an
        // explicit deny, and marked. No deletion journal is written.
        delivery::set_session_excluded(&conn, &identity, true).unwrap();
        delivery::set_job_session(&conn, job, &identity, false).unwrap();
        conn.execute(
            "INSERT INTO delivery_erased_sessions(source,session_id,erased_ms) VALUES('codex',?,1)",
            [id],
        )
        .unwrap();
        assert!(delivery::is_erased(&conn, &identity).unwrap());
        assert!(!directory.path().join("deleted-uploads.json").exists());
        // Any request to the workspace (an unregister, an integration
        // cleanup) is counted and answered.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(AtomicUsize::new(0));
        let counted = requests.clone();
        let server = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            while let Ok((mut stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });
        let root = tempfile::tempdir().unwrap();
        let config = Config {
            paths: CorePaths::for_socket(root.path().join("core.sock")).unwrap(),
            home: root.path().into(),
            app_data_dir: root.path().join("app-data"),
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "Test Desk".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let (core, _) = Core::new(config);
        let registration: Registration = serde_json::from_value(serde_json::json!({
            "name":"manual", "agentID":"manual-id", "target":{"kind":"codex","id":id},
            "title":"Manual session", "baseURL":base, "registeredAt":"2026-11-02T00:00:00Z",
            "workspaceKey":"rk_live_test"
        }))
        .unwrap();
        core.store
            .update(|store| {
                store.cloud = Some(CloudWorkspace {
                    key: Secret::new("rk_live_test"),
                    base_url: base,
                    account_workspace_id: Some("workspace".into()),
                    ..Default::default()
                });
                assert!(store.add(registration, Secret::new("at_live_test")));
            })
            .unwrap();
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(
            root.path().join("must-not-include"),
        )));
        uploader.attach(Install::from_json(&serde_json::json!({
            "site_url":"https://agentrelay.com", "workspace_id":"workspace",
            "directory":directory.path().to_str().unwrap()
        })));
        tokio::time::timeout(
            Duration::from_secs(5),
            RelayUploads::default().sync(&core, &uploader),
        )
        .await
        .unwrap();
        assert_eq!(
            core.store.read(|store| store.registrations.len()),
            1,
            "the registration stays"
        );
        assert_eq!(requests.load(Ordering::SeqCst), 0, "no cleanup request was sent");
        assert!(delivery::is_explicitly_excluded(&conn, &identity).unwrap());
        server.abort();
    }

    #[test]
    fn sharing_everything_needs_nothing() {
        let sessions = read(&[("codex:a", true, false)]);
        let mut requested = BTreeSet::new();
        assert!(pending(
            &keys(&["codex:a"]),
            SharingMode::All,
            &sessions,
            &mut requested
        )
        .is_empty());
    }
}
