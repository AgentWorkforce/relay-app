//! Private route integration with fixture-owned account/setup/inbox and explicit
//! OS proof injection. The shipping route always selects SystemHost.
use super::*;
use crate::attestation_route::tests::{
    fixture_with, registration as registered, Fixture, WORKSPACE,
};
use agent_relay_node::relay::{
    sessions::{CallerMiss, DiscoveredSession, SessionDirectory},
    workspace::Secret,
};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};
const SID: &str = "native-test";
const HELPER: i32 = 74101;
const NATIVE: i32 = 74100;
const CHILD: i32 = 74102;
const TEXT: &str = "[via Agent Relay] synthetic peer message";
#[derive(Clone)]
struct Peers {
    processes: BTreeMap<i32, proof::Process>,
    images: BTreeMap<i32, PathBuf>,
    arguments: BTreeMap<i32, Vec<String>>,
    trusted: bool,
}
impl proof::Evidence for Peers {
    fn process(&self, pid: i32) -> Option<proof::Process> {
        self.processes.get(&pid).cloned()
    }
    fn executable(&self, pid: i32) -> Option<PathBuf> {
        self.images.get(&pid).cloned()
    }
    fn arguments(&self, pid: i32) -> Vec<String> {
        self.arguments.get(&pid).cloned().unwrap_or_default()
    }
    fn trusted_relay_helper(&self, pid: i32, expected: &Path) -> bool {
        self.trusted && self.images.get(&pid).is_some_and(|p| p == expected)
    }
    fn signed_native(&self, pid: i32) -> bool {
        self.trusted && pid == NATIVE
    }
    fn signed_runtime(&self, pid: i32) -> bool {
        self.trusted && pid == CHILD
    }
    fn holds_session(&self, pid: i32, sid: &str) -> bool {
        pid == CHILD && sid == SID
    }
    fn same_file(&self, actual: &Path, expected: &Path) -> bool {
        actual == expected
    }
}
struct FixtureHost {
    runtime: runtime::Runtime,
    peers: Mutex<Peers>,
    seals: AtomicUsize,
}
impl Host for FixtureHost {
    fn runtime(&self, _: &Path) -> Option<runtime::Runtime> {
        Some(self.runtime.clone())
    }
    fn evidence(&self, _: &DevinConfig) -> Box<dyn proof::Evidence> {
        Box::new(self.peers.lock().unwrap().clone())
    }
    fn static_signed(&self, _: &runtime::Runtime) -> bool {
        self.seals.fetch_add(1, Ordering::SeqCst);
        true
    }
    fn dead(&self, original: &proof::Process) -> bool {
        self.peers
            .lock()
            .unwrap()
            .processes
            .get(&original.pid)
            .is_some_and(|now| now != original)
    }
}
struct Empty;
impl SessionDirectory for Empty {
    fn sessions(&self) -> Vec<DiscoveredSession> {
        vec![]
    }
    fn caller(&self, _: i32) -> Result<DiscoveredSession, CallerMiss> {
        Err(CallerMiss::NotASession)
    }
}
fn binding_input() -> Binding {
    Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: WORKSPACE.into(),
        account_id: "user-1".into(),
    }
}
fn account(f: &Fixture) -> Arc<Account> {
    f.core
        .plugins
        .account
        .as_ref()
        .unwrap()
        .clone()
        .as_any()
        .downcast::<Account>()
        .unwrap()
}
fn request(op: &str) -> Request {
    Request { method:"POST".into(), path:ROUTE.into(), body:serde_json::to_vec(&json!({"binding":binding_input(),"generation":"fixture-gen","op":op,"session":SID,"child":CHILD,"ticket":"1_fixture","delivery_id":"delivery-one","digest":hash(TEXT)})).unwrap(), ..Default::default() }
}
fn body(request: &mut Request, update: impl FnOnce(&mut Value)) {
    let mut value: Value = serde_json::from_slice(&request.body).unwrap();
    update(&mut value);
    request.body = serde_json::to_vec(&value).unwrap();
}
fn fixture() -> (Fixture, Arc<FixtureHost>) {
    let f = fixture_with(|_| Arc::new(Empty));
    f.core.rediscover_workspace();
    f.installer
        .select(vec!["devin".into()], Some(&binding_input()), None)
        .unwrap();
    f.installer.set_provider_credentials(
        &binding_input(),
        BTreeMap::from([("devin".into(), "synthetic-provider-grant".into())]),
    );
    assert!(f.installer.devin_connection_ready(&binding_input()));
    let root = &f.core.config().home;
    let runtime = runtime::Runtime {
        bundle: root.join("Devin.app"),
        executable: root.join("devin"),
        native: root.join("native"),
        version: "3.17.16".into(),
    };
    let args = super::super::settings::arguments(
        &f.core,
        &binding_input(),
        "fixture-gen",
        &runtime.executable,
    );
    let choice = setup::Choice::new(
        super::super::settings::scope(&binding_input()),
        "fixture-gen",
        setup::entry(
            &super::super::settings::entry_id(&f.core),
            &f.installer.copilot_helper(),
            &args,
        ),
    )
    .unwrap();
    setup::configure(
        &super::super::settings::state_path(&f.core),
        &root.join("fixture-registry.json"),
        choice,
        true,
        Some(true),
    )
    .unwrap();
    f.core
        .store
        .update(|store| {
            assert!(store.add(
                registered("devin", Target::new(SessionKind::Devin, SID)),
                Secret::new("synthetic-agent-token")
            ));
        })
        .unwrap();
    let uid = agent_relay_node::relay::peer::current_uid();
    let controller = std::process::id() as i32;
    let processes = [
        (NATIVE, 1),
        (HELPER, NATIVE),
        (CHILD, HELPER),
        (controller, 1),
    ]
    .into_iter()
    .map(|(pid, parent)| {
        (
            pid,
            proof::Process {
                pid,
                parent,
                uid,
                start: pid as u64,
            },
        )
    })
    .collect();
    let images = BTreeMap::from([
        (NATIVE, runtime.native.clone()),
        (HELPER, f.installer.copilot_helper()),
        (CHILD, runtime.executable.clone()),
    ]);
    let arguments = BTreeMap::from([
        (
            HELPER,
            std::iter::once("helper".into()).chain(args).collect(),
        ),
        (
            CHILD,
            vec![
                "devin".into(),
                "acp".into(),
                "--process-model".into(),
                "in-process".into(),
            ],
        ),
    ]);
    (
        f,
        Arc::new(FixtureHost {
            runtime,
            peers: Mutex::new(Peers {
                processes,
                images,
                arguments,
                trusted: true,
            }),
            seals: AtomicUsize::new(0),
        }),
    )
}
async fn call(
    f: &Fixture,
    host: Arc<FixtureHost>,
    request: &Request,
) -> Result<Value, OutboundError> {
    route_with(
        account(f),
        &f.outbound,
        HELPER,
        agent_relay_node::relay::peer::current_uid(),
        request,
        host,
    )
    .await
}
fn reserve_fixture(
    f: &Fixture,
    host: &FixtureHost,
) -> (control::Lease<Registration, Active>, DevinConfig) {
    let envelope: Envelope = serde_json::from_slice(&request("submit").body).unwrap();
    let a = account(f);
    let initial = current(&f.core, &a, &envelope, host).unwrap();
    let peer = verify(
        &initial,
        agent_relay_node::relay::peer::current_uid(),
        HELPER,
        &envelope,
    )
    .unwrap();
    let bound = binding(
        &f.core,
        &envelope,
        &initial,
        peer,
        registration(&f.core, SID).unwrap(),
    );
    let lease = a.devin_dispatch.lease(bound.clone()).unwrap();
    let config = initial.config.clone();
    std::fs::create_dir_all(config.inbox()).unwrap();
    agent_relay_node::platform::fs::set_mode(&config.data_dir, 0o700).unwrap();
    agent_relay_node::platform::fs::set_mode(&config.inbox(), 0o700).unwrap();
    agent_relay_node::platform::fs::write_private(
        &config.inbox().join(inbox::message_file(SID, "message-one")),
        TEXT.as_bytes(),
    )
    .unwrap();
    let who = consumer(&initial, &bound).unwrap();
    let claim = inbox::claim_exact(&config, SID, "message-one", TEXT, &who)
        .unwrap()
        .unwrap();
    lease
        .submit("1_fixture", &format!("delivery-one:{}", hash(TEXT)), || {
            Ok(Active {
                receipt: claim.receipt,
                delivery_id: "delivery-one".into(),
                message_id: "message-one".into(),
                text: TEXT.into(),
            })
        })
        .unwrap();
    (lease, config)
}

#[tokio::test]
async fn shipped_default_route_refuses_unverified_peer_and_strict_envelopes() {
    let (f, host) = fixture();
    let request = request("poll");
    let error = f
        .outbound
        .handle(
            HELPER,
            agent_relay_node::relay::peer::current_uid(),
            &request,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, "devin_wake_unavailable");
    assert!(account(&f).devin_dispatch.bindings().unwrap().is_empty());
    let mut unknown = request.clone();
    body(&mut unknown, |v| {
        v["provider_authority"] = json!(true);
    });
    assert!(call(&f, host.clone(), &unknown).await.is_err());
    assert!(route_with(
        account(&f),
        &f.outbound,
        HELPER,
        agent_relay_node::relay::peer::current_uid() + 1,
        &request,
        host
    )
    .await
    .is_err());
}

#[tokio::test]
async fn bootstrap_checks_static_seals_once_but_idle_off_polls_do_not() {
    let (f, host) = fixture();
    let mut bootstrap = request("bootstrap");
    body(&mut bootstrap, |v| {
        for key in ["session", "child", "ticket", "delivery_id", "digest"] {
            v.as_object_mut().unwrap().remove(key);
        }
    });
    assert_eq!(
        call(&f, host.clone(), &bootstrap).await.unwrap()["ready"],
        true
    );
    account(&f).devin_dispatch.pause();
    for _ in 0..3 {
        assert_eq!(
            call(&f, host.clone(), &request("poll")).await.unwrap()["offers"],
            json!([])
        );
    }
    assert_eq!(host.seals.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn busy_new_ticket_keeps_existing_lease_and_receipt_authority() {
    let (f, host) = fixture();
    let (lease, _) = reserve_fixture(&f, &host);
    let mut lost = request("submit");
    body(&mut lost, |v| {
        v["ticket"] = json!("2_lost");
    });
    assert!(call(&f, host.clone(), &lost).await.is_err());
    assert!(account(&f)
        .devin_dispatch
        .lookup(lease.binding().peer.helper.uid, HELPER, HELPER as u64)
        .unwrap()
        .is_some());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    let mut done = request("finish");
    body(&mut done, |v| {
        v["outcome"] = json!("in_doubt");
    });
    assert_eq!(call(&f, host, &done).await.unwrap()["settled"], true);
    assert!(account(&f).devin_dispatch.off_confirmed());
}

#[tokio::test]
async fn final_admission_and_zero_write_finish_refuse_a_claim_without_core_offer_origin() {
    let (f, host) = fixture();
    let (_, config) = reserve_fixture(&f, &host);
    account(&f).devin_dispatch.pause();
    assert!(call(&f, host.clone(), &request("begin_write"))
        .await
        .is_err());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    let mut done = request("finish");
    body(&mut done, |v| {
        v["outcome"] = json!("not_submitted");
    });
    assert!(call(&f, host, &done).await.is_err());
    assert!(!inbox::pending_exact(&config, SID, "message-one").unwrap());
    assert!(!account(&f).devin_dispatch.off_confirmed());
}

#[tokio::test]
async fn stale_current_binding_blocks_new_work_but_saved_receipt_proof_can_settle() {
    let (f, host) = fixture();
    let (_, config) = reserve_fixture(&f, &host);
    f.cloud.generation.fetch_add(1, Ordering::SeqCst);
    f.installer
        .select(Vec::new(), Some(&binding_input()), None)
        .unwrap();
    assert!(call(&f, host.clone(), &request("begin_write"))
        .await
        .is_err());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    // A generic fixture claim is deliberately not a Core-recorded offer;
    // it must not be restored/adopted by the managed offer wrapper.
    assert!(call(&f, host.clone(), &request("defer")).await.is_err());
    assert!(!inbox::pending_exact(&config, SID, "message-one").unwrap());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    let mut done = request("finish");
    body(&mut done, |v| {
        v["outcome"] = json!("in_doubt");
    });
    assert_eq!(
        call(&f, host.clone(), &done).await.unwrap()["settled"],
        true
    );
    assert!(account(&f).devin_dispatch.off_confirmed());
    assert_eq!(host.seals.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn failed_dynamic_proof_does_not_retire_a_live_unwritten_grant() {
    let (f, host) = fixture();
    reserve_fixture(&f, &host);
    host.peers.lock().unwrap().trusted = false;
    assert!(call(&f, host.clone(), &request("begin_write"))
        .await
        .is_err());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    host.peers.lock().unwrap().trusted = true;
    assert!(call(&f, host, &request("defer")).await.is_err());
    assert!(!account(&f).devin_dispatch.off_confirmed());
}

#[tokio::test]
async fn authenticated_zero_write_defer_tombstone_refuses_delayed_submit() {
    let (f, host) = fixture();
    account(&f).devin_dispatch.pause();
    assert!(
        call(&f, host.clone(), &request("poll")).await.unwrap()["offers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(&f, host.clone(), &request("defer")).await.unwrap()["deferred"],
        true
    );
    account(&f).devin_dispatch.resume();
    assert!(call(&f, host, &request("submit")).await.is_err());
    assert!(account(&f).devin_dispatch.off_confirmed());
}

#[tokio::test]
async fn actual_write_ack_and_finish_use_saved_proof_after_child_exit_and_cloud_change() {
    let (f, host) = fixture();
    let (lease, config) = reserve_fixture(&f, &host);
    lease
        .begin_write("1_fixture", |active| {
            inbox::submitted(&config, &active.receipt).map_err(|_| control::Refused::Unavailable)
        })
        .unwrap();
    account(&f).devin_dispatch.pause();
    assert!(!account(&f).devin_dispatch.off_confirmed());
    host.peers.lock().unwrap().processes.remove(&CHILD);
    f.cloud.generation.fetch_add(1, Ordering::SeqCst);
    assert_eq!(
        call(&f, host.clone(), &request("written")).await.unwrap()["written"],
        true
    );
    assert!(account(&f).devin_dispatch.off_confirmed());
    let mut done = request("finish");
    body(&mut done, |v| {
        v["outcome"] = json!("inserted");
    });
    assert_eq!(call(&f, host, &done).await.unwrap()["settled"], true);
    assert!(!inbox::pending_exact(&config, SID, "message-one").unwrap());
}

#[tokio::test]
async fn receipt_scope_generation_and_child_must_match_original_lease() {
    let (f, host) = fixture();
    reserve_fixture(&f, &host);
    for (key, value) in [
        ("generation", json!("another-generation")),
        ("child", json!(CHILD + 1)),
        ("session", json!("another-session")),
    ] {
        let mut wrong = request("finish");
        body(&mut wrong, |v| {
            v["outcome"] = json!("in_doubt");
        });
        body(&mut wrong, |v| {
            v[key] = value;
        });
        assert!(call(&f, host.clone(), &wrong).await.is_err());
        assert!(!account(&f).devin_dispatch.off_confirmed());
    }
    let mut wrong = request("finish");
    body(&mut wrong, |v| {
        v["outcome"] = json!("in_doubt");
    });
    body(&mut wrong, |v| {
        v["binding"]["account_id"] = json!("another-owner");
    });
    assert!(call(&f, host.clone(), &wrong).await.is_err());
    assert!(!account(&f).devin_dispatch.off_confirmed());
    let mut done = request("finish");
    body(&mut done, |v| {
        v["outcome"] = json!("in_doubt");
    });
    assert_eq!(call(&f, host, &done).await.unwrap()["settled"], true);
}

#[tokio::test]
async fn unoffered_submission_refusal_does_not_retire_the_verified_live_lease() {
    let (f, host) = fixture();
    account(&f).devin_dispatch.pause();
    assert_eq!(
        call(&f, host.clone(), &request("poll")).await.unwrap()["offers"],
        json!([])
    );
    account(&f).devin_dispatch.resume();
    assert!(call(&f, host.clone(), &request("submit")).await.is_err());
    let saved = account(&f)
        .devin_dispatch
        .lookup(
            agent_relay_node::relay::peer::current_uid(),
            HELPER,
            HELPER as u64,
        )
        .unwrap()
        .unwrap();
    assert_eq!(saved.binding().registration.target.id, SID);
    assert_eq!(
        call(&f, host, &request("defer")).await.unwrap()["deferred"],
        true
    );
    assert!(account(&f).devin_dispatch.off_confirmed());
}
