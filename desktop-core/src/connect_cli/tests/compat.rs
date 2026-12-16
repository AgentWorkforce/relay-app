use super::*;

#[cfg(unix)]
#[test]
fn create_routing_reads_capability_from_an_isolated_mock_core() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let cases = [
        ("older", json!({"ok":true,"data":{}}), false),
        (
            "signed out",
            json!({"ok":false,"code":"sign_in_required"}),
            false,
        ),
        (
            "Control off",
            json!({"ok":true,"control":true,"enabled":false}),
            true,
        ),
        (
            "Control on",
            json!({"ok":true,"control":true,"enabled":true}),
            true,
        ),
    ];
    for (name, answer, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("core.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let started = Instant::now();
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && started.elapsed() < Duration::from_secs(10) =>
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("mock core was not called: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            let mut reader = BufReader::new(stream);
            for id in [1, 2] {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["id"], id);
                if id == 1 {
                    assert_eq!(request["method"], "hello");
                } else {
                    assert_eq!(request["method"], "connect.capabilities");
                }
                let result = if id == 1 { json!({}) } else { answer.clone() };
                writeln!(
                    reader.get_mut(),
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                )
                .unwrap();
            }
        });
        let args = vec![
            "--session".to_owned(),
            format!("mock-capability-{name}-{}", std::process::id()),
            "--socket".to_owned(),
            socket.to_string_lossy().into_owned(),
            "create".to_owned(),
            "--task".to_owned(),
            "task".to_owned(),
        ];
        assert_eq!(handles(&args), expected, "{name}");
        server.join().unwrap();
    }
}
