//! The group and sharing writes, through `AccountMethods::call` itself (the
//! real dispatch, with a real `Uploader` attached to a mock Control): an
//! agent session is refused every write before any request is sent; the
//! reads still answer; the person's writes still reach Control.

use super::*;
use crate::account::Account;
use crate::history::uploader::{Install, ProcessRunner, Uploader};
use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccess, CloudAccount, CloudError};
use agent_relay_node::relay::daemon::{Config, Plugins};
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::protocol::ErrorKind;
use agent_relay_node::relay::workspace::Secret;
use serde_json::json;
use std::sync::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const WS: &str = "ws-1";
const GROUP: &str = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10";
const SESSION: &str = "session-1";

/// Mock Control: records `METHOD path` for every request and answers each
/// route with an empty but well-formed body.
struct Control {
    site: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Control {
    async fn start() -> Control {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let shared = seen.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let shared = shared.clone();
                tokio::spawn(async move {
                    let (read, mut write) = stream.into_split();
                    let mut reader = BufReader::new(read);
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_owned();
                    let path = parts.next().unwrap_or_default().to_owned();
                    let mut length = 0usize;
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).await.unwrap();
                        if header.trim().is_empty() {
                            break;
                        }
                        if let Some((name, value)) = header.trim().split_once(':') {
                            if name.eq_ignore_ascii_case("content-length") {
                                length = value.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).await.unwrap();
                    shared.lock().unwrap().push(format!("{method} {path}"));
                    let answer = if path.ends_with("/access/groups") {
                        json!({ "access": {}, "groups": [] })
                    } else if path.ends_with("/members") && method == "GET" {
                        json!({ "members": [] })
                    } else if path.ends_with("/directory/groups") && method == "GET" {
                        json!({ "groups": [] })
                    } else {
                        json!({})
                    };
                    let body = answer.to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = write.write_all(response.as_bytes()).await;
                });
            }
        });
        Control { site, seen }
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// The signed-in person on the mock Control's site.
struct Person {
    site: String,
}

impl CloudAccess for Person {
    fn account(&self) -> Option<CloudAccount> {
        Some(CloudAccount {
            site_url: self.site.clone(),
            workspace_id: WS.into(),
            user_id: Some("user-admin".into()),
        })
    }

    fn agent_owner(&self) -> Option<AgentOwner> {
        None
    }

    fn request(
        &self,
        _method: &'static str,
        _path: String,
        _body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        Box::pin(async { Err(CloudError::Unreachable) })
    }

    fn credential(&self, _refused: Option<Secret>) -> BoxFuture<'_, Option<(String, Secret)>> {
        let site = self.site.clone();
        Box::pin(async move { Some((site, Secret::new("person-bearer"))) })
    }
}

struct Rig {
    control: Control,
    core: Arc<Core>,
    methods: AccountMethods,
    uploader: Arc<Uploader>,
    _home: tempfile::TempDir,
}

impl Rig {
    async fn new() -> Rig {
        let control = Control::start().await;
        let home = tempfile::tempdir().unwrap();
        let root = home.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(root.join("core.sock")).unwrap(),
            home: root.clone(),
            app_data_dir: root.join("app-data"),
            env: Default::default(),
            version: "test".into(),
            host_name: "test".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let plugins = Plugins {
            sessions: Arc::new(super::tests::AgentCaller),
            cloud: Arc::new(Person {
                site: control.site.clone(),
            }),
            ..Plugins::default()
        };
        let (core, _signals) = Core::with_plugins(config.clone(), plugins);
        let uploader = Arc::new(Uploader::new(Arc::new(ProcessRunner::new(
            root.join("no-probe"),
        ))));
        uploader.attach(Install::from_json(&json!({
            "site_url": control.site,
            "workspace_id": WS,
        })));
        assert!(uploader.target().is_some(), "the mock install is attached");
        let account = Arc::new(Account::new(
            &config.env,
            &config.app_data_dir,
            uploader.clone(),
        ));
        Rig {
            control,
            core,
            methods: AccountMethods(account),
            uploader,
            _home: home,
        }
    }

    async fn call(&self, context: &CallContext, method: &str, params: Value) -> Result<Value, RpcError> {
        self.methods
            .call(&self.core, context, method, params)
            .await
            .unwrap_or_else(|| panic!("{method} is answered by AccountMethods::call"))
    }
}

fn writes() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        ("sessions.access_groups.add", json!({ "session_id": SESSION, "group_id": GROUP }), "POST"),
        ("sessions.access_groups.remove", json!({ "session_id": SESSION, "group_id": GROUP }), "DELETE"),
        ("directory_groups.create", json!({ "display_name": "Platform" }), "POST"),
        ("directory_groups.rename", json!({ "group_id": GROUP, "display_name": "Science" }), "PATCH"),
        ("directory_groups.retire", json!({ "group_id": GROUP }), "DELETE"),
        ("directory_groups.members.add", json!({ "group_id": GROUP, "user_id": "user-mo" }), "POST"),
        ("directory_groups.members.remove", json!({ "group_id": GROUP, "user_id": "user-mo" }), "DELETE"),
    ]
}

fn reads() -> Vec<(&'static str, Value)> {
    vec![
        ("sessions.access_groups.list", json!({ "session_id": SESSION })),
        ("sessions.access_groups.directory", json!({ "session_id": SESSION })),
        ("directory_groups.list", json!({})),
        ("directory_groups.members", json!({ "group_id": GROUP })),
    ]
}

fn agent() -> CallContext {
    CallContext {
        peer_pid: Some(4105),
        connection_id: Some(1),
    }
}

fn person() -> CallContext {
    CallContext {
        peer_pid: None,
        connection_id: Some(2),
    }
}

#[tokio::test]
async fn an_agent_session_is_refused_every_group_and_sharing_write_through_call() {
    let rig = Rig::new().await;
    let target = rig.uploader.target();
    assert_eq!(writes().len(), PERSON_WRITES.len());
    for (method, params, _) in writes() {
        let refused = rig.call(&agent(), method, params).await.unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused, "{method}");
        assert!(refused.message.contains("inside an agent session"), "{method}: {}", refused.message);
    }
    // Refused before any side effect: Control saw nothing, and the attached
    // install is as it was.
    assert!(rig.control.seen().is_empty(), "{:?}", rig.control.seen());
    assert_eq!(rig.uploader.target(), target);
}

#[tokio::test]
async fn reads_still_answer_an_agent_session_through_call() {
    let rig = Rig::new().await;
    for (method, params) in reads() {
        let answer = rig.call(&agent(), method, params).await;
        let answer = answer.unwrap_or_else(|error| panic!("{method} answers: {error:?}"));
        assert_eq!(answer["outcome"], "ok", "{method}: {answer}");
    }
    let seen = rig.control.seen();
    assert!(seen.iter().all(|request| request.starts_with("GET ")), "{seen:?}");
    for route in ["/access/groups", "/directory/groups", "/members"] {
        assert!(seen.iter().any(|request| request.ends_with(route)), "{route} in {seen:?}");
    }
}

#[tokio::test]
async fn the_persons_writes_still_reach_control_through_call() {
    let rig = Rig::new().await;
    for (method, params, verb) in writes() {
        let before = rig.control.seen().len();
        let answer = rig.call(&person(), method, params).await;
        let answer = answer.unwrap_or_else(|error| panic!("{method} answers the person: {error:?}"));
        assert!(answer.get("outcome").is_some(), "{method}: {answer}");
        let sent: Vec<String> = rig.control.seen()[before..].to_vec();
        assert!(
            sent.iter().any(|request| request.starts_with(&format!("{verb} "))),
            "{method} sends {verb}: {sent:?}"
        );
    }
}
