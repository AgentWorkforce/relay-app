use super::*;
#[tokio::test]
async fn incomplete_and_oversized_frames_are_bounded_and_never_parsed() {
    let mut line = Vec::new();
    let mut broken = BufReader::new(&b"{\"jsonrpc\":\"2.0\"}"[..]);
    assert_eq!(
        frame(&mut broken, &mut line).await.unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    line.clear();
    let bytes = vec![b'x'; MAX_FRAME + 1];
    let mut oversized = BufReader::new(&bytes[..]);
    assert_eq!(
        frame(&mut oversized, &mut line).await.unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    line.clear();
    let mut valid = BufReader::new(&b"{\"jsonrpc\":\"2.0\",\"id\":1}\n"[..]);
    assert_eq!(
        frame(&mut valid, &mut line).await.unwrap().unwrap()["id"],
        1
    );
    assert!(frame(&mut valid, &mut line).await.unwrap().is_none());
}
#[tokio::test]
async fn blocked_client_writes_have_a_deadline() {
    let (mut writer, _reader) = tokio::io::duplex(1);
    let error = write(&mut writer, &serde_json::json!({"id":1}))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}
#[tokio::test]
async fn cancelling_a_read_preserves_its_partial_json_frame() {
    let (mut sender, receiver) = tokio::io::duplex(1024);
    let mut reader = BufReader::new(receiver);
    let mut line = Vec::new();
    sender.write_all(b"{\"id\":").await.unwrap();
    tokio::select! {biased;_ = frame(&mut reader,&mut line)=>panic!("frame is incomplete"),_ = tokio::time::sleep(Duration::from_millis(10))=>{}}
    assert_eq!(&line, b"{\"id\":");
    sender.write_all(b"1}\n").await.unwrap();
    assert_eq!(
        frame(&mut reader, &mut line).await.unwrap().unwrap()["id"],
        1
    );
    assert!(line.is_empty());
}

#[cfg(unix)]
mod pipes {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{DuplexStream, ReadHalf},
        sync::Notify,
    };
    const CHILD: &str = r#"
import json,sys
pending=None
for line in sys.stdin:
 f=json.loads(line); m=f.get('method'); p=f.get('params',{}); result=None
 if m=='initialize': result={'protocolVersion':1,'agentInfo':{'name':'synthetic Devin'}}
 elif m=='session/new': result={'sessionId':'synthetic-test'}
 elif m=='session/prompt':
  if p['prompt'][0]['text']=='wait': pending=f['id']
  else: result={'stopReason':'end_turn'}
 elif m=='session/cancel' and pending:
  print(json.dumps({'jsonrpc':'2.0','id':pending,'result':{'stopReason':'cancelled'}}),flush=True);pending=None
 if result is not None: print(json.dumps({'jsonrpc':'2.0','id':f['id'],'result':result}),flush=True)
"#;
    #[derive(Default)]
    struct Gate {
        block: bool,
        started: Notify,
        release: Notify,
        settled: Notify,
        outcomes: Mutex<Vec<(String, Delivery)>>,
    }
    impl Authority for Gate {
        fn submit<'a>(&'a self, _: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move {
                self.started.notify_one();
                if self.block {
                    self.release.notified().await;
                }
                true
            })
        }
        fn settle<'a>(
            &'a self,
            ticket: &'a str,
            outcome: Delivery,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async move {
                self.outcomes.lock().unwrap().push((ticket.into(), outcome));
                self.settled.notify_one();
            })
        }
    }
    async fn read(reader: &mut BufReader<ReadHalf<DuplexStream>>, line: &mut Vec<u8>) -> Value {
        tokio::time::timeout(Duration::from_secs(5), frame(reader, line))
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    }
    fn request(id: u64, method: &str, params: Value) -> Value {
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    }
    async fn setup(
        gate: Arc<Gate>,
    ) -> (
        tokio::io::WriteHalf<DuplexStream>,
        BufReader<ReadHalf<DuplexStream>>,
        mpsc::Sender<Relay>,
        tokio::task::JoinHandle<io::Result<()>>,
    ) {
        let child = tokio::process::Command::new("python3")
            .args(["-u", "-c", CHILD])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (server, client) = tokio::io::duplex(64 * 1024);
        let (sr, sw) = tokio::io::split(server);
        let (cr, mut cw) = tokio::io::split(client);
        let mut cr = BufReader::new(cr);
        let (tx, rx) = mpsc::channel(1);
        let task = tokio::spawn(async move { run(child, sr, sw, rx, gate.as_ref()).await });
        let mut line = Vec::new();
        write(
            &mut cw,
            &request(1, "initialize", json!({"protocolVersion":2})),
        )
        .await
        .unwrap();
        assert_eq!(
            read(&mut cr, &mut line).await["result"]["protocolVersion"],
            2
        );
        write(
            &mut cw,
            &request(2, "session/new", json!({"cwd":"/tmp","mcpServers":[]})),
        )
        .await
        .unwrap();
        assert_eq!(
            read(&mut cr, &mut line).await["result"]["sessionId"],
            "synthetic-test"
        );
        (cw, cr, tx, task)
    }
    fn relay(ticket: &str, text: &str) -> Relay {
        Relay {
            session: "synthetic-test".into(),
            ticket: ticket.into(),
            message: format!("message-{ticket}"),
            text: text.into(),
        }
    }
    #[tokio::test]
    async fn repeated_idle_wakes_cross_real_child_pipes_with_one_receipt_each() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        for ticket in ["one", "two"] {
            tx.send(relay(ticket, "peer text")).await.unwrap();
            let mut saw_running = false;
            loop {
                let event = read(&mut reader, &mut line).await;
                if event["params"]["update"]["state"] == "running" {
                    saw_running = true;
                }
                if event["params"]["update"]["state"] == "idle" {
                    break;
                }
            }
            assert!(saw_running);
        }
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![
                ("one".into(), Delivery::Inserted),
                ("two".into(), Delivery::Inserted)
            ]
        );
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn native_stop_during_authorization_never_writes_a_provider_prompt() {
        let gate = Arc::new(Gate {
            block: true,
            ..Default::default()
        });
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay("stop", "peer text")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
            .await
            .unwrap();
        write(&mut client,&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        assert_eq!(
            read(&mut reader, &mut line).await["params"]["update"]["state"],
            "idle"
        );
        tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
            .await
            .unwrap();
        gate.release.notify_one();
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("stop".into(), Delivery::NotSubmitted)]
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(50), frame(&mut reader, &mut line))
                .await
                .is_err()
        );
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn native_close_stops_only_the_owned_child_before_its_reply() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay("close", "wait")).await.unwrap();
        loop {
            if read(&mut reader, &mut line).await["params"]["update"]["state"] == "running" {
                break;
            }
        }
        write(
            &mut client,
            &request(3, "session/close", json!({"sessionId":"synthetic-test"})),
        )
        .await
        .unwrap();
        let mut idle = false;
        loop {
            let event = read(&mut reader, &mut line).await;
            if event["params"]["update"]["state"] == "idle" {
                idle = true;
            }
            if event["id"] == 3 {
                assert_eq!(event["result"], json!({}));
                break;
            }
        }
        assert!(idle);
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("close".into(), Delivery::InDoubt)]
        );
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
