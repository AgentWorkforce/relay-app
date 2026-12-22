use super::*;
use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccess, CloudAccount};
use agent_relay_node::relay::daemon::{Config, Plugins};
use agent_relay_node::relay::paths::CorePaths;
use futures_util::future::BoxFuture;
use serde_json::json;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

struct FakeCloud {
    signed_in: bool,
    paths: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<Result<Value, CloudError>>>,
}

impl CloudAccess for FakeCloud {
    fn account(&self) -> Option<CloudAccount> {
        self.signed_in.then(|| CloudAccount {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "ws-1".into(),
            user_id: Some("me".into()),
        })
    }
    fn agent_owner(&self) -> Option<AgentOwner> {
        None
    }
    fn request(
        &self,
        _method: &'static str,
        path: String,
        _body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        self.paths.lock().unwrap().push(path);
        let answer = self.answers.lock().unwrap().pop_front();
        Box::pin(async move { answer.unwrap_or(Err(CloudError::Unreachable)) })
    }
}

fn core(
    signed_in: bool,
    answers: Vec<Result<Value, CloudError>>,
) -> (tempfile::TempDir, Arc<FakeCloud>, Arc<Core>) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let cloud = Arc::new(FakeCloud {
        signed_in,
        paths: Mutex::default(),
        answers: Mutex::new(answers.into()),
    });
    let config = Config {
        paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
        home: home.clone(),
        app_data_dir: home.join("app-data"),
        env: BTreeMap::new(),
        version: "test".into(),
        host_name: "Test Desk.local".into(),
        rediscover_every: Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    };
    let plugins = Plugins {
        cloud: cloud.clone(),
        ..Plugins::default()
    };
    let (core, _) = Core::with_plugins(config, plugins);
    (temp, cloud, core)
}

fn item(id: &str, source: &str, owner: &str) -> Value {
    json!({"sessionId": id, "source": source, "userIds": [owner], "title": " Fix it ",
           "projectId": "github.com/acme/web", "lastTs": "2026-12-20T10:00:00.000Z"})
}

fn touch(path: std::path::PathBuf) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "{}\n").unwrap();
}

#[tokio::test]
async fn only_the_persons_resumable_sessions_that_are_not_here_are_listed() {
    let codex = "01a2930b-01cc-71e2-a623-1fd34090db2a";
    let (home, cloud, core) = core(
        true,
        vec![Ok(json!({"nextCursor": "c+2", "items": [
            item("far", "claude", "me"),
            item("near", "claude", "me"),
            item(codex, "codex", "me"),
            item("teammate", "claude", "someone"),
            item("other-tool", "cursor", "me"),
        ]}))],
    );
    touch(home.path().join(".claude/projects/-work-web/near.jsonl"));
    touch(home.path().join(format!(
        ".codex/sessions/2026/12/20/rollout-2026-12-20T10-00-00-{codex}.jsonl"
    )));

    let page = list(
        &core,
        SessionsElsewhereParams {
            cursor: Some("c 1".into()),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        page.sessions,
        [SessionElsewhere {
            session_id: "far".into(),
            source: "claude".into(),
            title: Some("Fix it".into()),
            project: Some("github.com/acme/web".into()),
            last_active_ms: Some(1_797_760_800_000),
        }]
    );
    assert_eq!(page.next_cursor.as_deref(), Some("c+2"));
    assert_eq!(
        *cloud.paths.lock().unwrap(),
        ["/workspaces/ws-1/sessions?owner=me&metadata=deferred&cursor=c%201"]
    );
}

#[tokio::test]
async fn a_page_of_sessions_already_here_reads_on_but_not_forever() {
    let near =
        |next: &str| Ok(json!({"nextCursor": next, "items": [item("near", "claude", "me")]}));
    let (home, cloud, core) = core(
        true,
        vec![near("1"), near("2"), near("3"), near("4"), near("5")],
    );
    touch(home.path().join(".claude/projects/p/near.jsonl"));
    let page = list(&core, SessionsElsewhereParams::default())
        .await
        .unwrap();
    assert!(page.sessions.is_empty());
    assert_eq!(page.next_cursor.as_deref(), Some("4"));
    assert_eq!(cloud.paths.lock().unwrap().len(), MAX_PAGES);
}

#[tokio::test]
async fn a_server_without_the_list_and_a_signed_out_person_are_told_so() {
    let refusal = CloudError::Status {
        status: 400,
        message: Some("Invalid session parameter: owner".into()),
        code: None,
    };
    let (_home, _, old) = core(true, vec![Err(refusal)]);
    let error = list(&old, SessionsElsewhereParams::default())
        .await
        .unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::Conflict);
    assert!(
        error.message.contains("server does not list"),
        "{}",
        error.message
    );

    let (_home, cloud, out) = core(false, vec![]);
    let error = list(&out, SessionsElsewhereParams::default())
        .await
        .unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::NotSignedIn);
    assert!(cloud.paths.lock().unwrap().is_empty());
}
