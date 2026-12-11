use super::super::super::runtime::identity_tests::Evidence;
use super::*;
use serde_json::json;
use std::sync::{atomic::Ordering, Arc};
#[cfg(unix)]
use tokio::net::UnixListener;

#[test]
fn connected_same_uid_peer_still_needs_signature_image_and_process_birth() {
    for fault in 0..5 {
        let evidence = Evidence::new();
        let info = evidence.info();
        let server = Server::new(evidence.expected.clone(), info.uid);
        let peer = PeerCredentials {
            uid: info.uid,
            pid: Some(info.pid),
        };
        assert!(server.verify(&peer, &evidence));
        match fault {
            0 => evidence.signed.store(false, Ordering::SeqCst),
            1 => evidence.process.lock().unwrap().as_mut().unwrap().start += 1,
            2 => evidence.process.lock().unwrap().as_mut().unwrap().uid += 1,
            3 => {
                let other = evidence.expected.with_file_name("different-install");
                std::fs::write(&other, "fixture executable").unwrap();
                *evidence.executable.lock().unwrap() = other;
            }
            _ => *evidence.process.lock().unwrap() = None,
        }
        assert!(!server.verify(&peer, &evidence), "fault {fault}");
        assert!(!server.verify(
            &PeerCredentials {
                uid: info.uid,
                pid: None
            },
            &evidence
        ));
    }
}
#[cfg(unix)]
#[tokio::test]
async fn same_uid_listener_cannot_authorize_itself_with_a_success_body() {
    let evidence = Evidence::new();
    evidence.signed.store(false, Ordering::SeqCst);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fake-core.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut byte = [0];
        // The untrusted endpoint receives no registration or request body.
        assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
    });
    let server = Server::new(evidence.expected.clone(), evidence.info().uid);
    assert_eq!(
        exchange(&path, b"{}", &server, &evidence)
            .await
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    peer.await.unwrap();
}
#[cfg(unix)]
#[tokio::test]
async fn response_envelopes_require_the_same_live_peer_before_and_after_io() {
    for (body, replace, expected) in [
        (json!({"ok":true,"data":{"ready":true}}), false, true),
        (json!({"ok":false,"data":{"ready":true}}), false, false),
        (json!({"ready":true}), false, false),
        (json!({"ok":true,"data":{"ready":true}}), true, false),
    ] {
        let evidence = Arc::new(Evidence::new());
        let server = Server::new(evidence.expected.clone(), evidence.info().uid);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let during = evidence.clone();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).await.unwrap();
                request.push(byte[0]);
            }
            assert!(std::str::from_utf8(&request)
                .unwrap()
                .starts_with("POST /devin/acp HTTP/1.1\r\n"));
            stream.read_exact(&mut [0; 2]).await.unwrap();
            if replace {
                during.process.lock().unwrap().as_mut().unwrap().start += 1;
            }
            let body = serde_json::to_vec(&body).unwrap();
            stream
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes(),
                )
                .await
                .unwrap();
            stream.write_all(&body).await.unwrap();
        });
        let response = exchange(&path, b"{}", &server, evidence.as_ref()).await;
        assert_eq!(
            response.is_ok(),
            expected,
            "replace={replace}: {response:?}"
        );
        peer.await.unwrap();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn closed_response_uses_the_captured_peer_but_still_rechecks_its_live_birth() {
    for replace in [false, true] {
        let evidence = Evidence::new();
        let server = Server::new(evidence.expected.clone(), evidence.info().uid);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("closed-core.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.read_exact(&mut [0; 1]).await.unwrap();
            let body = br#"{"ok":true,"data":{"ready":true}}"#;
            stream
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes(),
                )
                .await
                .unwrap();
            stream.write_all(body).await.unwrap();
            stream.shutdown().await.unwrap();
            drop(stream);
            closed_tx.send(()).unwrap();
        });
        let mut stream = CoreStream::connect(&path).await.unwrap();
        let captured = stream.peer_credentials().unwrap();
        assert!(server.verify(&captured, &evidence));
        stream.write_all(b"x").await.unwrap();
        let bytes = read_response(&mut stream).await.unwrap();
        // Deterministically close the actual remote endpoint before the
        // product's final verification; no scheduler delay stands in for it.
        closed_rx.await.unwrap();
        if replace {
            evidence.process.lock().unwrap().as_mut().unwrap().start += 1;
        }
        let response = verified_payload(&server, &evidence, &captured, &bytes);
        assert_eq!(
            response.is_ok(),
            !replace,
            "replace={replace}: {response:?}"
        );
        task.await.unwrap();
    }
}
