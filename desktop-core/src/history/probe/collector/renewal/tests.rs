//! When the History an install uploads to stops taking uploads: what makes
//! the collector ask Cloud, and what it moves for.
use super::*;
use crate::history::cloud::tests::{read_http_request, write_http_response};
use crate::history::probe::history_destination::job_config;
use crate::history::probe::live::tests::isolated_home;
use std::sync::Mutex;

/// One HTTP server that answers every request with `answer(method, path)` and
/// keeps what it was asked and with which bearer.
struct Server {
    url: String,
    asked: Arc<Mutex<Vec<(String, String)>>>,
}

impl Server {
    fn start(answer: impl Fn(&str) -> (&'static str, serde_json::Value) + Send + 'static) -> Self {
        Self::reading(move |line, _| answer(line))
    }

    /// [`Server::start`] whose `answer` also reads the request's body.
    fn reading(
        answer: impl Fn(&str, &str) -> (&'static str, serde_json::Value) + Send + 'static,
    ) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (line, headers, body) = read_http_request(&mut stream);
                let line = line.rsplit_once(' ').unwrap().0.to_owned();
                let bearer = headers.get("authorization").cloned().unwrap_or_default();
                let (status, body) = answer(&line, &body);
                log.lock().unwrap().push((line, bearer));
                write_http_response(&mut stream, status, &body.to_string());
            }
        });
        Self { url, asked }
    }

    /// How many requests started with `line`.
    fn asked(&self, line: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(l, _)| l.starts_with(line)).count()
    }
}

/// How the Cloud under test answers.
#[derive(Clone)]
struct Cloud {
    /// The History it names, and issues sessions for.
    history: String,
    org: &'static str,
    workspace: &'static str,
    user: &'static str,
    credentials: (&'static str, &'static str),
    status: &'static str,
}

impl Cloud {
    fn naming(history: &str) -> Self {
        Self {
            history: history.to_owned(),
            org: "org",
            workspace: "workspace",
            user: "account",
            credentials: ("404 Not Found", "history_upload_direct_off"),
            status: "200 OK",
        }
    }

    fn start(self) -> Server {
        Server::start(move |line| {
            if line.ends_with("/relayhistory/upload-credentials") {
                return (self.credentials.0, json!({"error": self.credentials.1}));
            }
            let answer = if line.ends_with("/relayhistory/origin") {
                json!({"workspace": self.workspace, "origin": self.history, "audience": self.history})
            } else if line.ends_with("/relayhistory/session") {
                session(self.org, self.workspace, &self.history)
            } else if line.ends_with("/auth/whoami") {
                json!({"user": {"id": self.user}})
            } else {
                return ("404 Not Found", json!({"error": "not_found"}));
            };
            (self.status, answer)
        })
    }
}

fn session(org: &str, workspace: &str, history: &str) -> serde_json::Value {
    json!({
        "baseUrl": history, "orgId": org, "workspaceId": workspace,
        "accessToken": "rth_at_new", "refreshToken": "rth_rt_new",
        "accessTokenExpiresAt": "2999-01-01T00:00:00Z", "scopes": ["rth:sync"],
    })
}

const SESSION: &str = "POST /cloud/api/v1/workspaces/workspace/relayhistory/session";
const ORIGIN: &str = "GET /cloud/api/v1/workspaces/workspace/relayhistory/origin";

/// An install that shares everything, has one session to upload and signed in
/// to `site` while its History was `history`.
struct Installed {
    directory: std::path::PathBuf,
    config: Config,
}

impl Installed {
    fn at(home: &Path, site: &str, history: &str) -> Self {
        let directory = home.join("install");
        fs::create_dir_all(&directory).unwrap();
        std::env::set_var("RELAYHISTORY_HOME", &directory);
        std::env::set_var("CLOUD_API_ACCESS_TOKEN", "cld_at_person");
        let account = destination::account_id("org", Some("workspace"));
        let conn = delivery::open_db(&directory.join("history.db")).unwrap();
        delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('claude','one','Fix it',10)",
                [],
            )
            .unwrap();
        let job = delivery::create_job(&conn, &job_config(&account, true), now()).unwrap();
        let config: Config = serde_json::from_value(json!({
            "version": 1, "site_url": site, "account_id": "account", "org_id": "org",
            "workspace_id": "workspace", "history_url": history, "delivery_account": account,
            "job_id": job.job_id, "include_existing": true, "sharing_mode": "all",
            "acknowledge_uninspected_schedules": true,
        }))
        .unwrap();
        save_json(&directory.join("config.json"), &config).unwrap();
        let mut auth: StoredAuth = StoredAuth {
            base_url: history.to_owned(),
            access_token: "rth_at_old".into(),
            refresh_token: Some("rth_rt_old".into()),
            ..Default::default()
        };
        auth.org_id = Some("org".into());
        auth.workspace_id = Some("workspace".into());
        cloud::save_auth(&auth).unwrap();
        Self { directory, config }
    }

    fn conn(&self) -> Connection {
        delivery::open_db(&self.directory.join("history.db")).unwrap()
    }

    /// One delivery pass, whatever it ends in.
    fn pass(&self) {
        let _ = deliver_captured(&self.directory, &self.config, false);
    }

    fn verdict(&self) -> (String, Option<String>) {
        let status = delivery::status(&self.conn(), &self.config.job_id).unwrap();
        (status.state, status.failure)
    }

    /// Makes the job's failure one that has lasted, with its retry due.
    fn age(&self) {
        let conn = self.conn();
        let long_ago = now() - crate::history::delivery_status::SUSTAINED_FAILURE_MS - 60_000;
        conn.execute(
            "UPDATE delivery_jobs SET attempts=3,next_attempt_ms=0 WHERE id=?",
            [&self.config.job_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE delivery_batches SET created_ms=? WHERE job_id=?",
            rusqlite::params![long_ago, self.config.job_id],
        )
        .unwrap();
    }

    fn moved_to(&self) -> Option<String> {
        apply_move(&self.directory);
        let now = read_config(&self.directory).unwrap();
        (now.job_id != self.config.job_id).then_some(now.history_url)
    }
}

/// The origin the workspace moved away from: every route is a 404.
fn gone() -> Server {
    answering("404 Not Found")
}

fn answering(status: &'static str) -> Server {
    Server::start(move |_| (status, json!({"error": "gone"})))
}

/// A History that durably takes every batch.
fn receiving() -> Server {
    Server::reading(|line, body| {
        if line != "POST /v1/delivery/batches" {
            return ("404 Not Found", json!({"error": "not_found"}));
        }
        let request: serde_json::Value = serde_json::from_str(body).unwrap();
        let records = request["batch"]["records"].as_array().unwrap();
        let ids: Vec<_> = records.iter().map(|r| r["revision_id"].clone()).collect();
        let receipt = json!({
            "protocolVersion": 1, "batchId": request["batch"]["batch_id"],
            "acceptedRevisionIds": ids, "unsupportedRevisionIds": [],
            "acceptanceLevel": "durable",
        });
        ("200 OK", receipt)
    })
}

fn child(name: &str) -> Option<std::path::PathBuf> {
    isolated_home(&format!(
        "history::probe::collector::renewal::tests::{name}"
    ))
}

/// The session is refused and the old origin has no refresh route: nobody is
/// asked to sign in, and once it has lasted Cloud's answer moves it.
#[test]
fn a_refused_session_at_a_gone_history_moves_the_install() {
    let Some(home) = child("a_refused_session_at_a_gone_history_moves_the_install") else {
        return;
    };
    let (old, new) = (gone(), gone());
    let mut site = Cloud::naming(&new.url);
    site.credentials = ("401 Unauthorized", "unauthorized");
    let site = site.start();
    let install = Installed::at(&home, &site.url, &old.url);
    install.pass();
    assert!(old.asked("POST /v1/auth/token/refresh") >= 1);
    assert_eq!(
        install.verdict(),
        ("active".into(), Some("transient".into()))
    );
    assert_eq!(site.asked(ORIGIN), 0);
    install.age();
    install.pass();
    assert_eq!(install.moved_to().as_deref(), Some(new.url.as_str()));
    let kept = |url: &str| cloud::load_auth(Some(url)).unwrap();
    assert_eq!(kept(&new.url).unwrap().access_token, "rth_at_new");
    assert!(kept(&old.url).is_none());

    // The collector started next asks with the new session, and a refusal of
    // that one is refreshed there. The old origin hears nothing more.
    let before = old.asked("");
    let config = read_config(&install.directory).unwrap();
    let _ = deliver_captured(&install.directory, &config, false);
    assert_eq!(old.asked(""), before);
    assert!(new.asked("POST /v1/auth/token/refresh") >= 1);
    let asked = site.asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|(line, bearer)| line.ends_with("/upload-credentials")
                && bearer == "Bearer rth_at_new"),
        "{asked:?}"
    );
}

/// Direct uploads are off and the batch route is a 404, so nothing ever
/// refuses the session. Cloud is asked once that has lasted, not before.
#[test]
fn direct_uploads_off_and_no_batch_route_moves_the_install_once_it_lasts() {
    let Some(home) = child("direct_uploads_off_and_no_batch_route_moves_the_install_once_it_lasts")
    else {
        return;
    };
    let (old, new) = (gone(), receiving());
    let site = Cloud::naming(&new.url).start();
    let install = Installed::at(&home, &site.url, &old.url);
    install.pass();
    assert_eq!(old.asked("POST /v1/delivery/batches"), 1);
    assert_eq!(
        install.verdict(),
        ("active".into(), Some("transient".into()))
    );
    install.pass();
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (0, 0));
    assert_eq!(install.moved_to(), None);

    install.age();
    install.pass();
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (1, 1));
    assert_eq!(install.moved_to().as_deref(), Some(new.url.as_str()));
    // The next collector posts to the new History, with its session, and the
    // new History acknowledges what the old one never took.
    let config = read_config(&install.directory).unwrap();
    deliver_captured(&install.directory, &config, false).unwrap();
    let status = delivery::status(&install.conn(), &config.job_id).unwrap();
    assert!(status.acknowledged_records > 0);
    assert_eq!((status.pending_records, status.failure), (0, None));
    let asked = new.asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|(line, bearer)| line == "POST /v1/delivery/batches"
                && bearer == "Bearer rth_at_new"),
        "{asked:?}"
    );
}

/// The refresh route is missing for a moment, as during a deploy, and no Agent
/// Relay sign-in could renew the session. Its own next refresh brings uploads
/// back, so the missing route must not end in a request to sign in.
#[test]
fn a_missing_refresh_route_is_retried_not_a_lost_sign_in() {
    let Some(home) = child("a_missing_refresh_route_is_retried_not_a_lost_sign_in") else {
        return;
    };
    let route = Arc::new(AtomicBool::new(false));
    let back = route.clone();
    let refreshed = AtomicBool::new(false);
    let history = Server::start(move |line| match line {
        "POST /v1/auth/token/refresh" if !back.load(Ordering::Relaxed) => {
            ("404 Not Found", json!("not found"))
        }
        "POST /v1/auth/token/refresh" => {
            refreshed.store(true, Ordering::Relaxed);
            let pair = json!({"accessToken": "rth_at_next", "refreshToken": "rth_rt_next"});
            ("200 OK", pair)
        }
        _ if refreshed.load(Ordering::Relaxed) => ("503 Service Unavailable", json!({})),
        _ => ("401 Unauthorized", json!({})),
    });
    let site = Cloud::naming(&history.url).start();
    let install = Installed::at(&home, &site.url, &history.url);
    std::env::remove_var("CLOUD_API_ACCESS_TOKEN");
    let retrying = ("active".to_owned(), Some("transient".to_owned()));
    install.pass();
    assert!(history.asked("POST /v1/auth/token/refresh") >= 1);
    assert_eq!(install.verdict(), retrying);
    route.store(true, Ordering::Relaxed);
    install.age();
    install.pass();
    assert_eq!(install.verdict(), retrying);
    let kept = cloud::load_auth(Some(&history.url)).unwrap().unwrap();
    assert_eq!(kept.access_token, "rth_at_next");
}

/// An old History that answers its upload route 410 (or 405, 501) blocks the
/// job as nothing it takes. Cloud is asked at once, also for a job an earlier
/// build left blocked, and the run stops sending the moment it moves.
#[test]
fn a_history_that_refuses_every_upload_moves_the_install() {
    let Some(home) = child("a_history_that_refuses_every_upload_moves_the_install") else {
        return;
    };
    let (old, new) = (answering("410 Gone"), gone());
    let site = Cloud::naming(&new.url).start();
    let install = Installed::at(&home, &site.url, &old.url);
    install.pass();
    assert_eq!(
        install.verdict(),
        ("blocked".into(), Some("unsupported_evidence".into()))
    );
    let cancelled = AtomicBool::new(false);
    let _ = deliver_captured_with_stop(&install.directory, &install.config, false, &cancelled);
    assert!(bridge::change_pending(&install.directory));
    assert!(
        cancelled.load(Ordering::Relaxed),
        "every lane stops at once"
    );
    let before = old.asked("");
    let _ = deliver_captured_with_stop(&install.directory, &install.config, false, &cancelled);
    assert_eq!(old.asked(""), before);
    assert_eq!(install.moved_to().as_deref(), Some(new.url.as_str()));
}

/// The same refusal by the History Cloud still names moves nothing, keeps its
/// verdict, and asks Cloud once per interval.
#[test]
fn a_refusal_by_the_current_history_moves_nothing() {
    let Some(home) = child("a_refusal_by_the_current_history_moves_nothing") else {
        return;
    };
    let here = answering("410 Gone");
    let site = Cloud::naming(&here.url).start();
    let install = Installed::at(&home, &site.url, &here.url);
    let cancelled = AtomicBool::new(false);
    for _ in 0..3 {
        let _ = deliver_captured_with_stop(&install.directory, &install.config, false, &cancelled);
    }
    assert!(!cancelled.load(Ordering::Relaxed));
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (1, 0));
    assert_eq!(
        install.verdict(),
        ("blocked".into(), Some("unsupported_evidence".into()))
    );
    assert_eq!(install.moved_to(), None);
}

/// While a refresh holds the old History's rotation lock Cloud is not asked at
/// all, however many passes find it held; the first pass after it asks once.
#[test]
fn a_held_rotation_lock_asks_cloud_nothing() {
    let Some(home) = child("a_held_rotation_lock_asks_cloud_nothing") else {
        return;
    };
    let (old, new) = (gone(), gone());
    let site = Cloud::naming(&new.url).start();
    let install = Installed::at(&home, &site.url, &old.url);
    install.pass();
    let held = cloud::acquire_refresh_lock(&old.url).unwrap();
    for _ in 0..3 {
        install.age();
        install.pass();
    }
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (0, 0));
    drop(held);
    install.age();
    install.pass();
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (1, 1));
    assert_eq!(install.moved_to().as_deref(), Some(new.url.as_str()));
}

fn stored_session_file(install: &Installed) -> std::path::PathBuf {
    fs::read_dir(install.directory.join("stages"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().ends_with(".auth.json"))
        .unwrap()
}

/// Without a stored session nothing is ever sent, so no failure could ask
/// Cloud where the workspace's History is. It is asked anyway.
#[test]
fn an_install_whose_session_is_missing_still_moves() {
    let Some(home) = child("an_install_whose_session_is_missing_still_moves") else {
        return;
    };
    let (old, new) = (gone(), gone());
    let site = Cloud::naming(&new.url).start();
    let install = Installed::at(&home, &site.url, &old.url);
    fs::remove_file(stored_session_file(&install)).unwrap();
    install.pass();
    assert_eq!(old.asked(""), 0);
    assert_eq!(install.moved_to().as_deref(), Some(new.url.as_str()));
}

/// An unreadable one is replaced in place when the History is still the same,
/// and the same pass uploads with it.
#[test]
fn an_unreadable_session_is_replaced_at_the_same_history() {
    let Some(home) = child("an_unreadable_session_is_replaced_at_the_same_history") else {
        return;
    };
    let here = receiving();
    let site = Cloud::naming(&here.url).start();
    let install = Installed::at(&home, &site.url, &here.url);
    fs::write(stored_session_file(&install), "{ half written").unwrap();
    deliver_captured(&install.directory, &install.config, false).unwrap();
    assert_eq!(install.moved_to(), None);
    let kept = cloud::load_auth(Some(&here.url)).unwrap().unwrap();
    assert_eq!(kept.access_token, "rth_at_new");
    assert_eq!(install.verdict(), ("active".into(), None));
}

/// Another member of the same workspace signed in to Agent Relay. The session
/// Cloud issues them names the install's organization, workspace and History,
/// and must not replace the install's own; nor may one whose person Cloud
/// cannot name.
#[test]
fn another_members_session_is_never_saved() {
    let Some(home) = child("another_members_session_is_never_saved") else {
        return;
    };
    let here = "http://127.0.0.1:8";
    let install = Installed::at(&home, "http://127.0.0.1:7", here);
    let renew = |site: &Server| {
        let api_url = format!("{}/cloud", site.url);
        cloud::renew_workspace_session(
            &api_url,
            "cld",
            "workspace",
            here,
            "org",
            &install.config.account_id,
            false,
        )
        .unwrap()
    };
    let kept = || cloud::load_auth(Some(here)).unwrap().unwrap().access_token;
    let mut other = Cloud::naming(here);
    other.user = "another";
    let outcome = renew(&other.start());
    assert_eq!(kept(), "rth_at_old");
    assert!(
        matches!(outcome, Renewal::Failed(RenewalFailure::WrongDestination)),
        "{outcome:?}"
    );
    let unnamed = Server::start(move |line| {
        if line.ends_with("/relayhistory/session") {
            ("200 OK", session("org", "workspace", here))
        } else {
            ("503 Service Unavailable", json!({}))
        }
    });
    let outcome = renew(&unnamed);
    assert_eq!(kept(), "rth_at_old");
    assert!(
        matches!(outcome, Renewal::Failed(RenewalFailure::CloudUnreachable)),
        "{outcome:?}"
    );
    let outcome = renew(&Cloud::naming(here).start());
    assert!(matches!(outcome, Renewal::Renewed(_)), "{outcome:?}");
    assert_eq!(kept(), "rth_at_new");
}

/// A History that is down, and one whose refresh is failing, stay where they
/// are however long it lasts: Cloud still names the same origin, is asked
/// once per interval, and issues nothing.
#[test]
fn a_history_outage_moves_nothing() {
    let Some(home) = child("a_history_outage_moves_nothing") else {
        return;
    };
    let down = Server::start(|line| match line {
        "POST /v1/delivery/batches" => ("401 Unauthorized", json!({})),
        _ => ("503 Service Unavailable", json!({})),
    });
    let site = Cloud::naming(&down.url).start();
    let install = Installed::at(&home, &site.url, &down.url);
    install.pass();
    // The progress heartbeat may refresh beside the upload.
    assert!(down.asked("POST /v1/auth/token/refresh") >= 1);
    assert_eq!(
        install.verdict(),
        ("active".into(), Some("transient".into()))
    );
    for _ in 0..3 {
        install.age();
        install.pass();
    }
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (1, 0));
    assert_eq!(
        install.verdict(),
        ("active".into(), Some("transient".into()))
    );
    assert_eq!(install.moved_to(), None);
}

/// Cloud failing beside the History names nothing to move to.
#[test]
fn a_cloud_outage_moves_nothing() {
    let Some(home) = child("a_cloud_outage_moves_nothing") else {
        return;
    };
    let (old, new) = (gone(), gone());
    let mut site = Cloud::naming(&new.url);
    site.status = "503 Service Unavailable";
    let site = site.start();
    let install = Installed::at(&home, &site.url, &old.url);
    install.pass();
    install.age();
    install.pass();
    assert_eq!((site.asked(ORIGIN), site.asked(SESSION)), (1, 0));
    assert_eq!(install.moved_to(), None);
}

/// Only a session for the same organization, workspace and person, at an
/// origin this build trusts from that site, is a move. None of them is saved.
#[test]
fn only_the_same_organization_workspace_and_person_move() {
    let _guard = crate::history::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let new = "http://127.0.0.1:9";
    let renew = |change: &dyn Fn(&mut Cloud)| {
        let mut answers = Cloud::naming(new);
        change(&mut answers);
        let site = answers.start();
        cloud::renew_workspace_session(
            &format!("{}/cloud", site.url),
            "cld",
            "workspace",
            "http://127.0.0.1:8",
            "org",
            "account",
            false,
        )
        .unwrap()
    };
    let store = tempfile::tempdir().unwrap();
    let previous = std::env::var_os("RELAYHISTORY_HOME");
    std::env::set_var("RELAYHISTORY_HOME", store.path());
    let outcomes = [
        renew(&|_| {}),
        renew(&|cloud| cloud.org = "another"),
        renew(&|cloud| cloud.workspace = "another"),
        renew(&|cloud| cloud.user = "another"),
        renew(&|cloud| cloud.history = "http://history.moved.example".into()),
    ];
    let saved = cloud::load_auth(Some(new)).unwrap();
    match previous {
        Some(value) => std::env::set_var("RELAYHISTORY_HOME", value),
        None => std::env::remove_var("RELAYHISTORY_HOME"),
    }
    assert!(saved.is_none());
    let [same, org, workspace, user, untrusted] = outcomes;
    assert!(matches!(same, Renewal::Moved(session) if session.base_url == new));
    for refused in [org, workspace, user] {
        assert!(
            matches!(refused, Renewal::Failed(RenewalFailure::WrongDestination)),
            "{refused:?}"
        );
    }
    assert!(matches!(
        untrusted,
        Renewal::Failed(RenewalFailure::CloudRefused)
    ));
}

/// Both control planes' answers are read; an origin that is not trusted from
/// that site, or an answer that names none, is not a move.
#[test]
fn a_named_origin_is_a_move_only_when_it_is_another_trusted_one() {
    let (here, there) = ("http://127.0.0.1:8", "http://127.0.0.1:9");
    let moved = |status: &'static str, answer: serde_json::Value| {
        let site = Server::start(move |_| (status, answer.clone()));
        cloud::history_moved(&format!("{}/cloud", site.url), "cld", "workspace", here)
    };
    assert!(moved("200 OK", json!({"origin": there})));
    assert!(moved(
        "200 OK",
        json!({"relayhistoryOrigin": there, "defaultOrigin": here})
    ));
    assert!(moved(
        "200 OK",
        json!({"relayhistoryOrigin": null, "defaultOrigin": there})
    ));
    assert!(!moved("200 OK", json!({"origin": here})));
    assert!(!moved(
        "200 OK",
        json!({"relayhistoryOrigin": here, "defaultOrigin": there})
    ));
    assert!(!moved(
        "200 OK",
        json!({"origin": "http://history.moved.example"})
    ));
    assert!(!moved("200 OK", json!({})));
    assert!(!moved("403 Forbidden", json!({"origin": there})));
    assert!(!moved("503 Service Unavailable", json!({"origin": there})));
}

/// A move waits while another control action holds the install, or has
/// changed it since this run read it.
#[test]
fn a_move_never_races_another_change_to_the_install() {
    let Some(home) = child("a_move_never_races_another_change_to_the_install") else {
        return;
    };
    let install = Installed::at(&home, "http://127.0.0.1:7", "http://127.0.0.1:8");
    let session = StoredAuth {
        base_url: "http://127.0.0.1:9".into(),
        ..Default::default()
    };
    let conn = install.conn();
    let record =
        |config: &Config| record_move(&conn, &install.directory, config, &session).unwrap();
    let held = bridge::control_lock(&install.directory).unwrap();
    assert!(!record(&install.config));
    drop(held);
    let mut stale = install.config.clone();
    stale.job_id = "older".into();
    assert!(!record(&stale));
    assert!(!bridge::change_pending(&install.directory));
    assert!(record(&install.config));
    // One move is recorded once.
    assert!(!record(&install.config));
    // None is recorded, and no session saved, once the install signed out.
    fs::remove_file(install.directory.join("sharing-change.json")).unwrap();
    fs::remove_dir_all(install.directory.join("stages")).unwrap();
    let config = install.directory.join("config.json");
    fs::rename(config, install.directory.join("signed-out.json")).unwrap();
    assert!(record_move(&conn, &install.directory, &install.config, &session).is_err());
    assert!(!bridge::change_pending(&install.directory));
    assert!(!install.directory.join("stages").exists());
}
