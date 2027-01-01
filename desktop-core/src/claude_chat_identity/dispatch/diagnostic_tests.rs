use super::*;

#[test]
fn profile_refusals_map_to_bounded_static_owner_diagnostics() {
    use super::super::super::evidence;
    for (reason, stage) in [
        (provider::Refusal::NotOptedIn, Stage::ProfileNotOptedIn),
        (provider::Refusal::Unauthorized, Stage::ProfileUnauthorized),
        (provider::Refusal::RateLimited, Stage::ProfileRateLimited),
        (provider::Refusal::Unavailable, Stage::ProfileUnavailable),
        (provider::Refusal::Limit, Stage::ProfileLimit),
        (provider::Refusal::Invalid, Stage::ProfileInvalid),
        (provider::Refusal::LoginChanged, Stage::ProfileLoginChanged),
        (
            provider::Refusal::Evidence(evidence::Refusal::ReceiptMismatch),
            Stage::ProfileEvidenceRefused,
        ),
    ] {
        assert_eq!(Stage::profile(reason), stage);
        let message = line(stage);
        assert!(message.len() < 80);
        assert!(message.starts_with("[claude-native] refused stage=profile_"));
        assert!(stage
            .name()
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c == b'_'));
    }
}

#[test]
fn diagnostics_do_not_change_the_public_refusal_or_optional_value() {
    let original = super::super::refused();
    let logged = super::super::refused_at(Stage::BindingUnavailable);
    assert_eq!(logged.status, original.status);
    assert_eq!(logged.code, original.code);
    assert_eq!(logged.message, original.message);
    assert_eq!(required(Some(42), Stage::LoginUnavailable), Some(42));
    assert_eq!(required(None::<u8>, Stage::LoginUnavailable), None);
}

#[test]
fn an_upstream_error_body_never_becomes_diagnostic_text() {
    use super::super::super::provider::{Login, Reader};
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).unwrap();
        let body = "private-provider-error private-account-id private-token";
        write!(
            stream,
            "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    struct SyntheticLogin;
    impl Login for SyntheticLogin {
        fn authorize(&self, request: ureq::Request) -> ureq::Request {
            request.set("Authorization", "Bearer private-synthetic-login")
        }
        fn fingerprint(&self) -> [u8; 32] {
            [1; 32]
        }
    }
    let reason = Reader::for_test(base, true)
        .profile(&SyntheticLogin)
        .unwrap_err();
    server.join().unwrap();
    let message = line(Stage::profile(reason));
    assert_eq!(
        message,
        "[claude-native] refused stage=profile_unauthorized"
    );
    assert!(!message.contains("private-"));
    assert!(!message.contains("http"));
}
