use super::*;
use std::io::Write;
use std::sync::Mutex;

#[derive(Clone)]
struct Output(Arc<Mutex<Vec<u8>>>);
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn binding() -> Binding {
    Binding {
        site_url: "https://relay.example".into(),
        workspace_id: "workspace".into(),
        account_id: "account".into(),
    }
}

type Posted = Arc<Mutex<Vec<Value>>>;

fn core(
    answer: impl Fn(&Value) -> Result<(u16, Vec<u8>), ()> + Send + Sync + 'static,
) -> (
    Posted,
    Arc<dyn Fn(&[u8]) -> Result<(u16, Vec<u8>), ()> + Send + Sync>,
) {
    let posted: Posted = Arc::default();
    let log = posted.clone();
    (
        posted,
        Arc::new(move |body: &[u8]| {
            let value: Value = serde_json::from_slice(body).unwrap();
            log.lock().unwrap().push(value.clone());
            answer(&value)
        }),
    )
}

fn ok(data: Value) -> Result<(u16, Vec<u8>), ()> {
    Ok((
        200,
        serde_json::to_vec(&json!({"ok":true,"data":data})).unwrap(),
    ))
}

#[test]
fn forwards_frames_with_only_the_binding_and_reports_close_at_eof() {
    let (started, observed) = std::sync::mpsc::channel();
    let (posted, post) = core(move |v| {
        if v.get("closed").is_some() {
            return ok(Value::Null);
        }
        let request = &v["request"];
        if request.get("id").is_none() {
            return ok(Value::Null);
        }
        started.send(()).unwrap();
        ok(json!({"jsonrpc":"2.0","id":request["id"],"result":{"pending":true}}))
    });
    let out = Output(Arc::default());
    let capture = out.clone();
    let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"send_relay_message\",\"arguments\":{\"to\":\"p\",\"text\":\"t\"}}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n";
    let input = SaturatedInput {
        input: std::io::Cursor::new(input.to_vec()),
        control_offset: (input.iter().position(|b| *b == b'\n').unwrap() + 1) as u64,
        started: observed,
        workers: 1,
        gated: false,
    };
    serve(input, out, binding(), post).unwrap();
    let rows = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    let rows: Vec<Value> = rows
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 1, "notifications are never answered");
    assert_eq!(rows[0]["result"]["pending"], true);
    let posted = posted.lock().unwrap();
    assert_eq!(posted.len(), 3);
    for envelope in posted.iter() {
        let mut keys: Vec<_> = envelope.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert!(
            keys == ["binding", "request"] || keys == ["binding", "closed"],
            "{keys:?}"
        );
        assert_eq!(envelope["binding"]["site_url"], "https://relay.example");
    }
    assert_eq!(posted.iter().filter(|row| row["closed"] == true).count(), 1);
}

#[test]
fn close_is_reported_even_after_a_framing_error() {
    let (posted, post) = core(|_| ok(Value::Null));
    let out = Output(Arc::default());
    let oversized = vec![b'x'; (1 << 20) + 2];
    assert!(serve(std::io::Cursor::new(oversized), out, binding(), post).is_err());
    assert_eq!(posted.lock().unwrap().last().unwrap()["closed"], true);
}

#[test]
fn batches_are_refused_without_forwarding() {
    let (posted, post) = core(|_| ok(Value::Null));
    let out = Output(Arc::default());
    let capture = out.clone();
    serve(
        std::io::Cursor::new(&b"[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]\n"[..]),
        out,
        binding(),
        post,
    )
    .unwrap();
    let rows = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(rows.contains("-32600"));
    assert_eq!(posted.lock().unwrap().len(), 1, "only the close is posted");
}

#[test]
fn core_failures_become_one_static_refusal_with_no_core_text() {
    let id = json!(9);
    for answer in [
        Err(()),
        Ok((
            409,
            br#"{"ok":false,"error":{"code":"secret /Users/me tk_x","message":"leak"}}"#.to_vec(),
        )),
        Ok((200, b"not json".to_vec())),
        Ok((
            200,
            br#"{"ok":true,"data":{"jsonrpc":"2.0","id":10,"result":{}}}"#.to_vec(),
        )),
        Ok((200, br#"{"ok":true,"data":"string"}"#.to_vec())),
        Ok((200, vec![b' '; (1 << 20) + 1])),
    ] {
        let out = reply(&id, answer);
        assert_eq!(out["id"], 9);
        assert_eq!(out["error"]["code"], -32000);
        assert_eq!(out["error"]["message"], REFUSED);
        assert!(REFUSED.contains("could not confirm whether"));
        assert!(REFUSED.contains("Do not repeat"));
        assert!(!REFUSED.contains("No action has run"));
        assert!(!out.to_string().contains("leak") && !out.to_string().contains("/Users"));
    }
    let ok = reply::<()>(
        &id,
        Ok((
            200,
            br#"{"ok":true,"data":{"jsonrpc":"2.0","id":9,"result":{"x":1}}}"#.to_vec(),
        )),
    );
    assert_eq!(ok["result"]["x"], 1);
}

#[test]
fn control_and_close_require_an_explicit_bounded_null_ack() {
    let failures = [
        Err(()),
        Ok((409, br#"{"ok":true,"data":null}"#.to_vec())),
        Ok((200, b"not json".to_vec())),
        Ok((200, br#"{"ok":false,"data":null}"#.to_vec())),
        Ok((200, br#"{"ok":true}"#.to_vec())),
        Ok((200, br#"{"ok":true,"data":{}}"#.to_vec())),
        Ok((200, b"null".to_vec())),
        Ok((200, vec![b' '; MAX_RESPONSE + 1])),
    ];
    for failure in failures {
        assert!(control_ack(failure.clone()).is_err());
        for notification in [false, true] {
            let posted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counted = posted.clone();
            let answer = failure.clone();
            let post = Arc::new(move |_: &[u8]| {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                answer.clone()
            });
            let input = if notification {
                &b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n"[..]
            } else {
                &b""[..]
            };
            assert!(serve(
                std::io::Cursor::new(input),
                Output(Arc::default()),
                binding(),
                post
            )
            .is_err());
            assert_eq!(
                posted.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "failed control must stop later frames and skip another close timeout"
            );
        }
    }
    assert!(control_ack(ok(Value::Null)).is_ok());
}

#[test]
fn credential_or_unknown_arguments_refuse_the_command_line() {
    for args in [
        vec![
            "--site",
            "https://x",
            "--workspace",
            "w",
            "--account",
            "a",
            "--token",
            "t",
        ],
        vec!["--site", "https://x", "--workspace", "w"],
        vec![
            "--site",
            "https://x",
            "--site",
            "https://y",
            "--workspace",
            "w",
            "--account",
            "a",
        ],
    ] {
        let args: Vec<String> = args.into_iter().map(str::to_owned).collect();
        assert_eq!(run(&args), 2, "{args:?}");
    }
}

#[test]
fn installer_arguments_are_the_ones_the_helper_accepts() {
    let installed = crate::claude_chat_identity::peer::arguments(
        "https://relay.example",
        "workspace",
        "account",
        true,
    );
    assert_eq!(installed[0], crate::claude_chat_identity::peer::SUBCOMMAND);
    let (parsed, dev, socket) = binding_with(&installed[1..], false).unwrap();
    assert!(dev && socket.is_none());
    assert_eq!(parsed.site_url, "https://relay.example");
}

fn args(extra: &[&str]) -> Vec<String> {
    let mut args = crate::claude_chat_identity::peer::arguments(
        "https://relay.example",
        "workspace",
        "account",
        false,
    );
    args.remove(0);
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    args
}

#[test]
fn the_installers_profile_socket_is_used_and_the_default_only_without_one() {
    let profile = "/profiles/aws/relay/session.sock";
    let (binding, socket) = configuration(&args(&["--socket", profile]), |_| {
        panic!("an explicit profile socket must not borrow the default pointer")
    })
    .unwrap();
    assert_eq!(socket, PathBuf::from(profile));
    assert_eq!(binding.workspace_id, "workspace");
    let mut asked = None;
    let (_, socket) = configuration(&args(&[]), |dev| {
        asked = Some(dev);
        Some(PathBuf::from("/default/pointed.sock"))
    })
    .unwrap();
    assert_eq!(socket, PathBuf::from("/default/pointed.sock"));
    assert_eq!(asked, Some(false));
    // No default installation: unavailable, never a guess.
    assert!(configuration(&args(&[]), |_| None).is_none());
}

#[test]
fn installer_arguments_with_a_profile_socket_match_what_core_expects() {
    // Core's peer check compares argv[1..] with the installer's exact list;
    // the helper parses that same list.
    let mut installed = crate::claude_chat_identity::peer::arguments(
        "https://relay.example",
        "workspace",
        "account",
        true,
    );
    installed.extend(["--socket".to_owned(), "/profiles/p/s.sock".to_owned()]);
    let (_, socket) = configuration(&installed[1..], |_| None).unwrap();
    assert_eq!(socket, PathBuf::from("/profiles/p/s.sock"));
}

#[test]
fn duplicate_or_empty_socket_arguments_refuse() {
    let pointed = |_| Some(PathBuf::from("/default.sock"));
    for extra in [
        &["--socket", "/a.sock", "--socket", "/a.sock"][..],
        &["--socket", "/a.sock", "--socket", "/b.sock"][..],
        &["--socket", ""][..],
        &["--socket"][..],
        &["--sock", "/a.sock"][..],
    ] {
        assert!(configuration(&args(extra), pointed).is_none(), "{extra:?}");
    }
    // The subcommand itself is not an argument the helper accepts.
    let mut with_subcommand = vec![crate::claude_chat_identity::peer::SUBCOMMAND.to_owned()];
    with_subcommand.extend(args(&[]));
    assert!(configuration(&with_subcommand, pointed).is_none());
}

/// The reader reaches the ninth frame only after every request worker has
/// entered the post callback. This schedule has no sleeps or scheduler guesses.
struct SaturatedInput {
    input: std::io::Cursor<Vec<u8>>,
    control_offset: u64,
    started: std::sync::mpsc::Receiver<()>,
    workers: usize,
    gated: bool,
}
impl std::io::Read for SaturatedInput {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(out)
    }
}
impl std::io::BufRead for SaturatedInput {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if !self.gated && self.input.position() >= self.control_offset {
            for _ in 0..self.workers {
                self.started
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|_| {
                        std::io::Error::other(
                            "request workers did not reach the deterministic barrier",
                        )
                    })?;
            }
            self.gated = true;
        }
        self.input.fill_buf()
    }
    fn consume(&mut self, bytes: usize) {
        self.input.consume(bytes);
    }
}

#[test]
fn ninth_cancellation_and_eof_reach_core_while_eight_requests_are_blocked() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (started, observed) = std::sync::mpsc::channel();
    let (closed, close_observed) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let cancellations = Arc::new(AtomicUsize::new(0));
    let blocked = release.clone();
    let counted = cancellations.clone();
    let post = Arc::new(move |body: &[u8]| {
        let envelope: Value = serde_json::from_slice(body).unwrap();
        if envelope["closed"] == true {
            closed.send(()).unwrap();
            return ok(Value::Null);
        }
        let request = &envelope["request"];
        if request["method"] == "notifications/cancelled" {
            counted.fetch_add(1, Ordering::SeqCst);
            return ok(Value::Null);
        }
        started.send(()).unwrap();
        let (lock, wake) = &*blocked;
        let mut ready = lock.lock().unwrap();
        while !*ready {
            ready = wake.wait(ready).unwrap();
        }
        ok(json!({"jsonrpc":"2.0","id":request["id"],"result":{}}))
    });
    let mut frames = Vec::new();
    for id in 0..MAX_IN_FLIGHT {
        let request = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"send_relay_message","arguments":{"to":"peer","text":"synthetic"}}});
        frames.extend(serde_json::to_vec(&request).unwrap());
        frames.push(b'\n');
    }
    let control_offset = frames.len() as u64;
    frames.extend(
        serde_json::to_vec(
            &json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":0}}),
        )
        .unwrap(),
    );
    frames.push(b'\n');
    let input = SaturatedInput {
        input: std::io::Cursor::new(frames),
        control_offset,
        started: observed,
        workers: MAX_IN_FLIGHT,
        gated: false,
    };
    let worker = std::thread::spawn(move || serve(input, Output(Arc::default()), binding(), post));
    // Even a regression must release its workers, so a missing control frame
    // fails this assertion instead of hanging the test process.
    let close_before_join = close_observed.recv_timeout(Duration::from_secs(5)).is_ok();
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    worker.join().unwrap().unwrap();
    assert!(
        close_before_join,
        "EOF must fence Core before waiting on request workers"
    );
    assert_eq!(
        cancellations.load(Ordering::SeqCst),
        1,
        "request capacity must never drop cancellation"
    );
}

fn failed_control_does_not_join_blocked_workers(cancel: bool) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (started, observed) = std::sync::mpsc::channel();
    let (finished, finished_observed) = std::sync::mpsc::channel();
    let (returned, result) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let controls = Arc::new(AtomicUsize::new(0));
    let blocked = release.clone();
    let counted = controls.clone();
    let post = Arc::new(move |body: &[u8]| {
        let envelope: Value = serde_json::from_slice(body).unwrap();
        let request = &envelope["request"];
        if envelope["closed"] == true || request.get("id").is_none() {
            counted.fetch_add(1, Ordering::SeqCst);
            return Err(());
        }
        started.send(()).unwrap();
        let mut ready = blocked.0.lock().unwrap();
        while !*ready {
            ready = blocked.1.wait(ready).unwrap();
        }
        finished.send(()).unwrap();
        ok(json!({"jsonrpc":"2.0","id":request["id"],"result":{}}))
    });
    let mut frames = Vec::new();
    for id in 0..MAX_IN_FLIGHT {
        frames.extend(
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call"})).unwrap(),
        );
        frames.push(b'\n');
    }
    let control_offset = frames.len() as u64;
    if cancel {
        frames.extend(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":0}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n");
    }
    let input = SaturatedInput {
        input: std::io::Cursor::new(frames),
        control_offset,
        started: observed,
        workers: MAX_IN_FLIGHT,
        gated: false,
    };
    let worker = std::thread::spawn(move || {
        let served = serve(input, Output(Arc::default()), binding(), post);
        returned.send(served).unwrap();
    });
    let returned_before_release = result.recv_timeout(Duration::from_secs(5));
    // Release even on regression, before assertions or joining the serve thread.
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    worker.join().unwrap();
    for _ in 0..MAX_IN_FLIGHT {
        finished_observed
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
    }
    assert_eq!(
        returned_before_release,
        Ok(Err(())),
        "failed control must exit the helper without joining blocked workers"
    );
    assert_eq!(
        controls.load(Ordering::SeqCst),
        1,
        "no later frame or close may delay failure"
    );
}

#[test]
fn failed_ninth_cancellation_exits_before_blocked_workers_complete() {
    failed_control_does_not_join_blocked_workers(true);
}

#[test]
fn failed_eof_close_exits_before_blocked_workers_complete() {
    failed_control_does_not_join_blocked_workers(false);
}
