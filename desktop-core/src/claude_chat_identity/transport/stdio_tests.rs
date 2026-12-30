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
    let (posted, post) = core(|v| {
        if v.get("closed").is_some() {
            return ok(Value::Null);
        }
        let request = &v["request"];
        if request.get("id").is_none() {
            return ok(Value::Null);
        }
        ok(json!({"jsonrpc":"2.0","id":request["id"],"result":{"pending":true}}))
    });
    let out = Output(Arc::default());
    let capture = out.clone();
    let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"send_relay_message\",\"arguments\":{\"to\":\"p\",\"text\":\"t\"}}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":1}}\n";
    serve(std::io::Cursor::new(&input[..]), out, binding(), post).unwrap();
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
    assert_eq!(posted.last().unwrap()["closed"], true);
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
