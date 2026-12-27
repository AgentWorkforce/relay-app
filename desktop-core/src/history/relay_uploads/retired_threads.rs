//! Apply Core's persisted Codex retirement marks to Desktop admission.

use agent_relay_node::relay::admission::Admission;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::state::now_ms;
use agent_relay_node::relay::store::{SessionKind, Store, Target};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(super) async fn admitted(
    core: &Core,
    policy: &super::UploaderPolicy,
    targets: Vec<Target>,
) -> Admission {
    let admission = super::admitted(core, &policy.uploader, &policy.uploads, targets.clone()).await;
    if matches!(admission, Admission::Unknown(_)) {
        return admission;
    }
    let now = now_ms();
    if !core.store.read(|store| {
        targets
            .iter()
            .any(|target| store.codex_thread_held(target, None, now))
    }) {
        return admission;
    }

    let sessions = core.plugins.sessions.clone();
    let wanted: HashSet<_> = targets
        .iter()
        .filter(|target| target.kind == SessionKind::Codex)
        .cloned()
        .collect();
    let updated = tokio::task::spawn_blocking(move || {
        sessions
            .sessions()
            .into_iter()
            .filter(|session| wanted.contains(&session.target))
            .filter_map(|session| Some((session.target, session.updated_at_ms?)))
            .collect::<HashMap<_, _>>()
    })
    .await
    .unwrap_or_default();

    // Read the marks after discovery, since Core can retire or register a
    // thread while the session directory is being read. Only Core writes marks.
    core.store
        .read(|store| without_held_threads(store, admission, &targets, &updated, now_ms()))
}

pub(super) fn without_held_threads(
    store: &Store,
    admission: Admission,
    targets: &[Target],
    updated: &HashMap<Target, i64>,
    now: i64,
) -> Admission {
    let held: BTreeSet<_> = targets
        .iter()
        .filter(|target| store.codex_thread_held(target, updated.get(*target).copied(), now))
        .collect();
    if held.is_empty() {
        return admission;
    }
    match admission {
        Admission::All => Admission::Only(
            targets
                .iter()
                .filter(|target| !held.contains(*target))
                .cloned()
                .collect(),
        ),
        Admission::Only(mut admitted) => {
            admitted.retain(|target| !held.contains(target));
            Admission::Only(admitted)
        }
        unknown @ Admission::Unknown(_) => unknown,
    }
}
