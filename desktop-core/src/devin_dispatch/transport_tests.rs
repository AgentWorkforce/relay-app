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
ignore_cancel=False
for line in sys.stdin:
 f=json.loads(line); m=f.get('method'); p=f.get('params',{}); result=None
 if m=='initialize': result={'protocolVersion':1,'agentInfo':{'name':'synthetic Devin'}}
 elif m=='session/new': result={'sessionId':'synthetic-test','modes':{'currentModeId':'normal','availableModes':[{'id':'normal','name':'Normal'},{'id':'edit','name':'Edit'}]}}
 elif m=='session/prompt':
  text=p['prompt'][0]['text']
  if text in ('wait','stubborn','permission'):
   pending=f['id'];ignore_cancel=text=='stubborn'
   if ignore_cancel:
    import time
    time.sleep(60)
   if text=='permission': print(json.dumps({'jsonrpc':'2.0','id':'permission','method':'session/request_permission','params':{'sessionId':'synthetic-test','toolCall':{'toolCallId':'tool','title':'Action'},'options':[{'optionId':'deny','kind':'reject_once','name':'Reject'}]}}),flush=True)
  else: result={'stopReason':'end_turn'}
 elif m=='session/set_mode': pass
 elif m=='session/cancel' and pending and not ignore_cancel:
  print(json.dumps({'jsonrpc':'2.0','id':pending,'result':{'stopReason':'cancelled'}}),flush=True);pending=None
 if result is not None: print(json.dumps({'jsonrpc':'2.0','id':f['id'],'result':result}),flush=True)
"#;
    #[derive(Default)]
    struct Gate {
        generation: std::sync::atomic::AtomicU64,
        block: bool,
        begin_block: bool,
        written_block: bool,
        written_started: Notify,
        written_release: Notify,
        begin_started: Notify,
        begin_release: Notify,
        submitted: std::sync::atomic::AtomicUsize,
        begun: std::sync::atomic::AtomicUsize,
        deferred: Mutex<Vec<String>>,
        started: Notify,
        release: Notify,
        settled: Notify,
        outcomes: Mutex<Vec<(String, Delivery)>>,
    }
    impl Authority for Gate {
        fn observe(&self, state: Option<(String, bool, u64)>) {
            if let Some((_, _, generation)) = state {
                self.generation
                    .store(generation, std::sync::atomic::Ordering::SeqCst);
            }
        }
        fn verify_child(&self, _: i32) -> bool {
            true
        }
        fn begin_write<'a>(
            &'a self,
            _: &'a Relay,
        ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move {
                self.begun.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.begin_started.notify_one();
                if self.begin_block {
                    self.begin_release.notified().await;
                }
                true
            })
        }
        fn written<'a>(&'a self, _: &'a str) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async move {
                self.written_started.notify_one();
                if self.written_block {
                    self.written_release.notified().await;
                }
            })
        }
        fn defer<'a>(&'a self, ticket: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move {
                self.deferred.lock().unwrap().push(ticket.into());
                self.settled.notify_one();
                true
            })
        }
        fn submit<'a>(&'a self, _: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
            Box::pin(async move {
                self.submitted
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
        let task = tokio::spawn(async move { run(child.into(), sr, sw, rx, gate.as_ref()).await });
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
    fn relay(gate: &Gate, ticket: &str, text: &str) -> Relay {
        Relay {
            session: "synthetic-test".into(),
            ticket: ticket.into(),
            message: format!("message-{ticket}"),
            text: text.into(),
            foreground_generation: gate.generation.load(std::sync::atomic::Ordering::SeqCst),
        }
    }
    #[tokio::test]
    async fn repeated_idle_wakes_cross_real_child_pipes_with_one_receipt_each() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        for ticket in ["one", "two"] {
            tx.send(relay(&gate, ticket, "peer text")).await.unwrap();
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
        tx.send(relay(&gate, "stop", "peer text")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.started.notified())
            .await
            .unwrap();
        write(&mut client,&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        assert_eq!(
            read(&mut reader, &mut line).await["params"]["update"]["state"],
            "idle"
        );
        gate.release.notify_one();
        tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
            .await
            .unwrap();
        assert!(gate.outcomes.lock().unwrap().is_empty());
        assert_eq!(*gate.deferred.lock().unwrap(), vec!["stop"]);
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
    async fn complete_human_turn_after_stop(
        client: &mut tokio::io::WriteHalf<DuplexStream>,
        reader: &mut BufReader<ReadHalf<DuplexStream>>,
    ) {
        write(client, &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        write(client, &request(3, "session/prompt", json!({"sessionId":"synthetic-test","prompt":[{"type":"text","text":"quick human turn"}]}))).await.unwrap();
        let (mut running, mut idle, mut replied) = (false, false, false);
        let mut inserted = None;
        let mut line = Vec::new();
        while !idle || !replied {
            let event = read(reader, &mut line).await;
            let update = &event["params"]["update"];
            if update["sessionUpdate"] == "user_message"
                && update["content"][0]["text"] == "quick human turn"
            {
                inserted = Some(update["messageId"].clone());
            }
            running |= update["state"] == "running";
            if running && update["state"] == "idle" {
                // ACP v2 acknowledges insertion with messageId; completion is
                // the correlated child result mapped to an idle state update.
                assert_eq!(event["params"]["sessionId"], "synthetic-test");
                assert_eq!(update["stopReason"], "end_turn");
                assert!(update["error"].is_null());
                idle = true;
            }
            if event["id"] == 3 {
                let inserted = inserted.as_ref().expect("human prompt must be echoed");
                assert!(inserted.as_str().is_some_and(|id| !id.is_empty()));
                assert_eq!(&event["result"]["messageId"], inserted);
                assert!(event["error"].is_null());
                replied = true;
            }
        }
    }

    #[tokio::test]
    async fn queued_work_cannot_cross_a_completed_same_session_stop_and_human_turn() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let stale = relay(&gate, "stale-queued", "peer");
        let generation = stale.foreground_generation;
        complete_human_turn_after_stop(&mut client, &mut reader).await;
        assert!(gate.generation.load(std::sync::atomic::Ordering::SeqCst) > generation);
        tx.send(stale).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
            .await
            .unwrap();
        assert_eq!(*gate.deferred.lock().unwrap(), vec!["stale-queued"]);
        assert_eq!(gate.submitted.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(gate.outcomes.lock().unwrap().is_empty());
        tx.send(relay(&gate, "fresh", "peer")).await.unwrap();
        let mut line = Vec::new();
        loop {
            if read(&mut reader, &mut line).await["params"]["update"]["state"] == "idle" {
                break;
            }
        }
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("fresh".into(), Delivery::Inserted)]
        );
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn a_completed_human_idle_aba_during_either_admission_phase_defers_the_old_grant() {
        for final_phase in [false, true] {
            let gate = Arc::new(Gate {
                block: !final_phase,
                begin_block: final_phase,
                ..Default::default()
            });
            let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
            let stale = relay(&gate, "stale-admission", "peer");
            let generation = stale.foreground_generation;
            tx.send(stale).await.unwrap();
            tokio::time::timeout(
                Duration::from_secs(5),
                (if final_phase {
                    &gate.begin_started
                } else {
                    &gate.started
                })
                .notified(),
            )
            .await
            .unwrap();
            complete_human_turn_after_stop(&mut client, &mut reader).await;
            assert!(gate.generation.load(std::sync::atomic::Ordering::SeqCst) > generation);
            (if final_phase {
                &gate.begin_release
            } else {
                &gate.release
            })
            .notify_one();
            tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
                .await
                .unwrap();
            assert_eq!(*gate.deferred.lock().unwrap(), vec!["stale-admission"]);
            assert!(gate.outcomes.lock().unwrap().is_empty());
            assert_eq!(
                gate.begun.load(std::sync::atomic::Ordering::SeqCst),
                usize::from(final_phase)
            );
            client.shutdown().await.unwrap();
            drop(reader);
            let _ = tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[tokio::test]
    async fn native_close_stops_only_the_owned_child_before_its_reply() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "close", "wait")).await.unwrap();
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
    #[tokio::test]
    async fn queued_offer_after_idle_stop_is_deferred_without_core_submit() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        write(&mut client, &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        assert_eq!(
            read(&mut reader, &mut line).await["params"]["update"]["state"],
            "idle"
        );
        tx.send(relay(&gate, "queued", "peer")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
            .await
            .unwrap();
        assert_eq!(gate.submitted.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(*gate.deferred.lock().unwrap(), vec!["queued"]);
        assert!(gate.outcomes.lock().unwrap().is_empty());
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn human_prompt_during_each_admission_phase_defers_uninserted_mail() {
        for final_phase in [false, true] {
            let gate = Arc::new(Gate {
                block: !final_phase,
                begin_block: final_phase,
                ..Default::default()
            });
            let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
            let mut line = Vec::new();
            tx.send(relay(&gate, "human", "peer")).await.unwrap();
            tokio::time::timeout(
                Duration::from_secs(5),
                (if final_phase {
                    &gate.begin_started
                } else {
                    &gate.started
                })
                .notified(),
            )
            .await
            .unwrap();
            write(
                &mut client,
                &request(
                    3,
                    "session/prompt",
                    json!({"sessionId":"synthetic-test","prompt":[{"type":"text","text":"wait"}]}),
                ),
            )
            .await
            .unwrap();
            loop {
                if read(&mut reader, &mut line).await["params"]["update"]["state"] == "running" {
                    break;
                }
            }
            (if final_phase {
                &gate.begin_release
            } else {
                &gate.release
            })
            .notify_one();
            tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
                .await
                .unwrap();
            assert_eq!(*gate.deferred.lock().unwrap(), vec!["human"]);
            assert!(gate.outcomes.lock().unwrap().is_empty());
            assert_eq!(
                gate.begun.load(std::sync::atomic::Ordering::SeqCst),
                usize::from(final_phase)
            );
            client.shutdown().await.unwrap();
            drop(reader);
            let _ = tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[tokio::test]
    async fn pending_native_config_during_each_admission_phase_defers_uninserted_mail() {
        for final_phase in [false, true] {
            let gate = Arc::new(Gate {
                block: !final_phase,
                begin_block: final_phase,
                ..Default::default()
            });
            let (mut client, reader, tx, task) = setup(gate.clone()).await;
            tx.send(relay(&gate, "config", "peer")).await.unwrap();
            tokio::time::timeout(
                Duration::from_secs(5),
                (if final_phase {
                    &gate.begin_started
                } else {
                    &gate.started
                })
                .notified(),
            )
            .await
            .unwrap();
            write(
            &mut client,
            &request(
                3,
                "session/set_config_option",
                json!({"sessionId":"synthetic-test","configId":"mode","type":"id","value":"edit"}),
            ),
        )
        .await
        .unwrap();
            // Both inputs become ready; biased native processing fences admission.
            (if final_phase {
                &gate.begin_release
            } else {
                &gate.release
            })
            .notify_one();
            tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
                .await
                .unwrap();
            assert_eq!(*gate.deferred.lock().unwrap(), vec!["config"]);
            assert!(gate.outcomes.lock().unwrap().is_empty());
            assert_eq!(
                gate.begun.load(std::sync::atomic::Ordering::SeqCst),
                usize::from(final_phase)
            );
            client.shutdown().await.unwrap();
            drop(reader);
            let _ = tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[tokio::test]
    async fn stop_during_final_admission_defers_grant_without_provider_write() {
        let gate = Arc::new(Gate {
            begin_block: true,
            ..Default::default()
        });
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "final-stop", "peer")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.begin_started.notified())
            .await
            .unwrap();
        write(&mut client, &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        assert_eq!(
            read(&mut reader, &mut line).await["params"]["update"]["state"],
            "idle"
        );
        gate.begin_release.notify_one();
        tokio::time::timeout(Duration::from_secs(5), gate.settled.notified())
            .await
            .unwrap();
        assert_eq!(*gate.deferred.lock().unwrap(), vec!["final-stop"]);
        assert!(gate.outcomes.lock().unwrap().is_empty());
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn disconnect_with_outstanding_permission_still_settles_indoubt() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "disconnect", "permission"))
            .await
            .unwrap();
        loop {
            if read(&mut reader, &mut line).await["params"]["update"]["state"] == "requires_action"
            {
                break;
            }
        }
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("disconnect".into(), Delivery::InDoubt)]
        );
    }
    #[tokio::test]
    async fn native_close_has_a_deadline_when_child_ignores_cancel() {
        let gate = Arc::new(Gate::default());
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "stubborn", "stubborn")).await.unwrap();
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
        loop {
            let event = read(&mut reader, &mut line).await;
            if event["id"] == 3 {
                break;
            }
        }
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("stubborn".into(), Delivery::InDoubt)]
        );
    }
    #[tokio::test]
    async fn stop_remains_responsive_while_write_acknowledgement_is_blocked() {
        let gate = Arc::new(Gate {
            written_block: true,
            ..Default::default()
        });
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "write-stop", "wait")).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.written_started.notified())
            .await
            .unwrap();
        loop {
            if read(&mut reader, &mut line).await["params"]["update"]["state"] == "running" {
                break;
            }
        }
        write(&mut client, &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}})).await.unwrap();
        loop {
            if read(&mut reader, &mut line).await["params"]["update"]["state"] == "idle" {
                break;
            }
        }
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("write-stop".into(), Delivery::InDoubt)]
        );
        assert!(gate.deferred.lock().unwrap().is_empty());
        gate.written_release.notify_one();
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn permission_decision_remains_responsive_during_blocked_write_ack() {
        let gate = Arc::new(Gate {
            written_block: true,
            ..Default::default()
        });
        let (mut client, mut reader, tx, task) = setup(gate.clone()).await;
        let mut line = Vec::new();
        tx.send(relay(&gate, "write-permission", "permission"))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.written_started.notified())
            .await
            .unwrap();
        let question = loop {
            let event = read(&mut reader, &mut line).await;
            if event["method"] == "session/request_permission" {
                break event;
            }
        };
        write(&mut client, &json!({"jsonrpc":"2.0","id":question["id"],"result":{"outcome":{"outcome":"selected","optionId":"deny"}}})).await.unwrap();
        assert_eq!(
            read(&mut reader, &mut line).await["params"]["update"]["state"],
            "running"
        );
        assert!(gate.deferred.lock().unwrap().is_empty());
        // EOF after an actual write is ambiguous, even with ack still pending.
        client.shutdown().await.unwrap();
        drop(reader);
        let _ = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            *gate.outcomes.lock().unwrap(),
            vec![("write-permission".into(), Delivery::InDoubt)]
        );
        assert!(gate.deferred.lock().unwrap().is_empty());
    }
    #[test]
    fn foreground_generation_exhaustion_is_sticky_across_later_accepted_manual_turns() {
        let gate = Gate::default();
        let mut bridge = Bridge::default();
        let mut epoch = ForegroundEpoch::default();
        let init = native_frame(
            &mut bridge,
            &request(1, "initialize", json!({"protocolVersion":2})),
            &gate,
            &mut epoch,
        )
        .unwrap();
        let Effect::Child(init) = &init[0] else {
            panic!("initialize must reach owned child")
        };
        child_frame(&mut bridge, &json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentInfo":{"name":"fixture"}}}), &gate, &mut epoch).unwrap();
        let open = native_frame(
            &mut bridge,
            &request(2, "session/new", json!({"cwd":"/tmp","mcpServers":[]})),
            &gate,
            &mut epoch,
        )
        .unwrap();
        let Effect::Child(open) = &open[0] else {
            panic!("new session must reach owned child")
        };
        child_frame(
            &mut bridge,
            &json!({"jsonrpc":"2.0","id":open["id"],"result":{"sessionId":"synthetic-test"}}),
            &gate,
            &mut epoch,
        )
        .unwrap();
        epoch.generation = Some(u64::MAX - 1);
        native_frame(&mut bridge, &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"synthetic-test"}}), &gate, &mut epoch).unwrap();
        assert_eq!(epoch.generation, Some(u64::MAX));
        for id in [3, 4] {
            let human = native_frame(&mut bridge, &request(id, "session/prompt", json!({"sessionId":"synthetic-test","prompt":[{"type":"text","text":"manual"}]})), &gate, &mut epoch).unwrap();
            assert_eq!(epoch.generation, None);
            let prompt = human
                .iter()
                .find_map(|effect| match effect {
                    Effect::Child(value) if value["method"] == "session/prompt" => Some(value),
                    _ => None,
                })
                .unwrap();
            child_frame(
                &mut bridge,
                &json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"end_turn"}}),
                &gate,
                &mut epoch,
            )
            .unwrap();
            assert!(bridge.can_relay("synthetic-test"));
            assert_eq!(epoch.generation, None);
            assert!(!epoch.can_relay(&bridge, &relay(&gate, "exhausted", "peer")));
        }
    }
}
