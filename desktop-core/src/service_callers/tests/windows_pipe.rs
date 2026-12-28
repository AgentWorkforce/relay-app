//! The actual owner-only Windows transport, with the same fake account,
//! registry and Relaycast as the platform-neutral service-caller tests.

use super::*;
use agent_relay_node::relay::transport::{CoreListener, CoreReadHalf, CoreStream, CoreWriteHalf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Pipe {
    reader: BufReader<CoreReadHalf>,
    writer: CoreWriteHalf,
    server: tokio::task::JoinHandle<()>,
    pid: i32,
    connection: u64,
}

impl Pipe {
    async fn open(fx: Arc<Fx>) -> Self {
        let connection = NEXT_CALLER_CONNECTION.fetch_add(1, Ordering::SeqCst);
        let endpoint = fx.path(&format!("pipe-{connection}"));
        let mut listener = CoreListener::bind(&endpoint).unwrap();
        let (accepted, connected) = tokio::join!(listener.accept(), CoreStream::connect(&endpoint));
        let accepted = accepted.unwrap();
        let credentials = accepted.peer_credentials().unwrap();
        assert_eq!(
            credentials.uid,
            agent_relay_node::relay::peer::current_uid()
        );
        let pid = credentials.pid.unwrap();
        assert_eq!(pid, std::process::id() as i32);
        // The fake process table does not know this real Windows PID.
        assert!(fx.callers.host.process(pid).is_none());
        let context = CallContext {
            peer_pid: Some(pid),
            connection_id: Some(connection),
        };
        let (read, mut write) = accepted.into_split();
        let server = tokio::spawn(async move {
            let mut reader = BufReader::new(read);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let request: Value = serde_json::from_str(&line).unwrap();
                let response = fx
                    .callers
                    .call(
                        &context,
                        request["method"].as_str().unwrap(),
                        request["params"].clone(),
                    )
                    .await
                    .unwrap();
                write
                    .write_all(
                        format!("{}\n", serde_json::to_string(&response).unwrap()).as_bytes(),
                    )
                    .await
                    .unwrap();
            }
            fx.callers.connection_closed(&context);
        });
        let (read, writer) = connected.unwrap().into_split();
        Self {
            reader: BufReader::new(read),
            writer,
            server,
            pid,
            connection,
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.writer
            .write_all(format!("{}\n", json!({"method":method,"params":params})).as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.reader.read_line(&mut line),
        )
        .await
        .expect("the pipe answers")
        .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn bind(&mut self, caller: &Caller) -> Value {
        let challenge = self
            .call("spawn_callers.challenge", json!({"caller_id":caller.id}))
            .await
            .unwrap();
        self.call(
            "spawn_callers.authenticate",
            json!({
                "challenge_id":challenge["challenge_id"],
                "authenticator":answer(caller, &challenge),
            }),
        )
        .await
        .unwrap();
        challenge
    }

    async fn close(self) {
        drop(self.reader);
        drop(self.writer);
        tokio::time::timeout(std::time::Duration::from_secs(10), self.server)
            .await
            .expect("close tears down the pipe binding")
            .unwrap();
    }
}

#[tokio::test]
async fn windows_named_pipe_authentication_and_spawn_admission_work() {
    let fx = Arc::new(Fx::new());
    let caller = fx.provision("flows").await;
    assert!(fx.call(APP, "spawn_callers.list", json!({})).await.is_ok());
    let mut pipe = Pipe::open(fx.clone()).await;
    pipe.bind(&caller).await;
    assert!(pipe.call("spawn_callers.identity", json!({})).await.is_ok());
    let resolved = connection_of(&fx, pipe.pid, pipe.connection).unwrap();
    let params = fx.invoke_params(&caller);
    let workspace = workspace();
    let permit = fx
        .callers
        .admit(
            &resolved,
            &SpawnCall {
                peer_pid: Some(pipe.pid),
                connection_id: Some(pipe.connection),
                workspace: &workspace,
                request: SpawnRequest::Invoke(&params),
            },
        )
        .unwrap();
    fx.callers
        .record(permit, &Ok(invocation_of("inv_windows", "wk_windows")))
        .unwrap();
    pipe.close().await;
}

#[tokio::test]
async fn windows_named_pipe_replay_and_an_unbound_connection_are_refused() {
    let fx = Arc::new(Fx::new());
    let caller = fx.provision("flows").await;
    let mut one = Pipe::open(fx.clone()).await;
    let challenge = one.bind(&caller).await;
    let replay = json!({"challenge_id":challenge["challenge_id"],"authenticator":answer(&caller,&challenge)});
    // Preserve the existing protocol: a bound connection cannot bind again;
    // a different connection has no matching challenge to authenticate.
    assert_kind(
        &one.call("spawn_callers.authenticate", replay.clone())
            .await
            .unwrap_err(),
        ErrorKind::Conflict,
        "already_bound",
    );
    let mut two = Pipe::open(fx.clone()).await;
    assert!(two.call("spawn_callers.identity", json!({})).await.is_err());
    assert_kind(
        &two.call("spawn_callers.authenticate", replay)
            .await
            .unwrap_err(),
        ErrorKind::Refused,
        "auth_failed",
    );
    one.close().await;
    two.close().await;
}

#[tokio::test]
async fn windows_named_pipe_close_and_revocation_end_the_binding() {
    let fx = Arc::new(Fx::new());
    let caller = fx.provision("flows").await;
    let mut pipe = Pipe::open(fx.clone()).await;
    pipe.bind(&caller).await;
    let (pid, connection) = (pipe.pid, pipe.connection);
    pipe.close().await;
    assert_kind(
        &connection_of(&fx, pid, connection).unwrap_err(),
        ErrorKind::Refused,
        "connection_closed",
    );
    let mut pipe = Pipe::open(fx.clone()).await;
    pipe.bind(&caller).await;
    fx.call(APP, "spawn_callers.revoke", json!({"caller_id":caller.id}))
        .await
        .unwrap();
    assert_kind(
        &pipe
            .call("spawn_callers.identity", json!({}))
            .await
            .unwrap_err(),
        ErrorKind::Refused,
        "binding_stale",
    );
    assert!(connection_of(&fx, pipe.pid, pipe.connection).is_err());
    pipe.close().await;
}

#[test]
fn windows_missing_invalid_and_foreign_peers_are_refused() {
    let fx = Fx::new();
    for pid in [None, Some(0), Some(-1)] {
        assert_eq!(
            super::super::peer::caller(&*fx.callers.host, pid),
            Err(Class::PeerUnreadable)
        );
    }
    assert_eq!(
        super::super::peer::caller(&*fx.callers.host, Some(STRANGER)),
        Err(Class::PeerUidMismatch)
    );
    assert_eq!(
        super::super::peer::management(&*fx.callers.host, Some(SESSION), false),
        Err(Class::PeerInSessionTree)
    );
}
