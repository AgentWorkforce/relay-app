use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

struct FakeLogin(Mutex<[u8; 32]>);
impl FakeLogin {
    fn new() -> Self {
        Self(Mutex::new([7; 32]))
    }
}
impl Login for FakeLogin {
    fn authorize(&self, request: ureq::Request) -> ureq::Request {
        request.set("Authorization", "Bearer synthetic-test-login")
    }
    fn fingerprint(&self) -> [u8; 32] {
        *self.0.lock().unwrap()
    }
}

/// A one-thread HTTP server answering each request with `respond(path)`.
/// Records request heads (synthetic values only).
struct Server {
    base: String,
    heads: Arc<Mutex<Vec<String>>>,
    hits: Arc<AtomicUsize>,
}

fn server(
    respond: impl Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + 'static,
) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heads: Arc<Mutex<Vec<String>>> = Arc::default();
    let hits: Arc<AtomicUsize> = Arc::default();
    let (log, count) = (heads.clone(), hits.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            count.fetch_add(1, Ordering::SeqCst);
            let path = head
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            log.lock().unwrap().push(head);
            let (status, headers, body) = respond(&path);
            let mut response = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (k, v) in headers {
                response.push_str(&format!("{k}: {v}\r\n"));
            }
            response.push_str("\r\n");
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    Server { base, heads, hits }
}

fn profile_body() -> Vec<u8> {
    serde_json::to_vec(&json!({"account":{"uuid":"acct-1","email_address":"x@example.invalid"},"organization":{"uuid":"org-1","name":"n"}})).unwrap()
}

const SESSION: &str = "cse_01synthetic";
const RECEIPT: &str = "native-chat-call-v1.synthetic-receipt-value-000000000000000000";
const TOOL: &str = "agent-relay-native__send_relay_message";

fn events(receipt: &str) -> Vec<Value> {
    let structured =
        json!({"agent_relay_native_call":{"v":1,"state":"pending","receipt":receipt}}).to_string();
    vec![
        json!({"payload":{"type":"control_request","request_id":"req_1","request":{
            "subtype":"remote_tool_call","name":TOOL,"input":{"to":"peer","text":"hi"},
            "tool_use_id":"toolu_1","device_call":{"session_id":SESSION},
            "envelope":{"call_id":"call_1","caller":{"kind":"ccr_container"}}}}}),
        json!({"payload":{"type":"control_response","response":{"subtype":"success","request_id":"req_1",
            "response":{"result":{"isError":false,"structuredContent":{"anthropic/remoteToolExecution":{
                "v":1,"outcome":"completed","disposition":"ran","is_error":false,"call_id":"call_1",
                "output":{"mcp_structured_content":structured}}}}}}}}),
    ]
}

/// A native page as the endpoint serves it: `{data, resume_cursor}`, plus
/// `extra` fields merged on top (a `null` value removes the field).
fn page_with(data: Vec<Value>, extra: Value) -> Vec<u8> {
    let mut page = json!({"data": data, "resume_cursor": "rc_synthetic_1"});
    for (key, value) in extra.as_object().cloned().unwrap_or_default() {
        if value.is_null() && key == "resume_cursor" {
            page.as_object_mut().unwrap().remove(&key);
        } else {
            page[key] = value;
        }
    }
    serde_json::to_vec(&page).unwrap()
}

/// A terminal page, or with `more` one that names a next cursor.
fn page(receipt: &str, more: bool) -> Vec<u8> {
    let extra = if more {
        json!({"next_cursor":"c2"})
    } else {
        json!({})
    };
    page_with(events(receipt), extra)
}

/// `count` events whose first two are the receipt call and response.
fn full(count: usize) -> Vec<Value> {
    let mut data = events(RECEIPT);
    data.resize(count, json!({"payload":{"type":"keep_alive"}}));
    data
}

fn routes(events: Vec<u8>) -> impl Fn(&str) -> (u16, Vec<(String, String)>, Vec<u8>) {
    move |path: &str| {
        if path == "/api/oauth/profile" {
            (200, vec![], profile_body())
        } else if path.starts_with("/v1/code/sessions/") {
            (200, vec![], events.clone())
        } else {
            (404, vec![], vec![])
        }
    }
}

fn arguments() -> Value {
    json!({"to":"peer","text":"hi"})
}

fn expected(arguments: &Value) -> Expected<'_> {
    Expected {
        session: SESSION,
        native_tool: TOOL,
        arguments,
        receipt_digest: Sha256::digest(RECEIPT.as_bytes()).into(),
    }
}

#[test]
fn profile_binds_account_and_organization_and_events_use_that_organization() {
    let s = server(routes(page(RECEIPT, false)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    assert_eq!(account.account, "acct-1");
    assert_eq!(account.organization, "org-1");
    let args = arguments();
    let found = reader.witness(&login, &account, &expected(&args)).unwrap();
    let Witnessed::Found(witness) = found else {
        panic!("{found:?}")
    };
    assert_eq!(witness.session, SESSION);
    assert_eq!(witness.call_id, "call_1");
    let heads = s.heads.lock().unwrap();
    assert!(heads[0].starts_with("GET /api/oauth/profile "));
    assert!(heads[1].starts_with(&format!(
        "GET /v1/code/sessions/{SESSION}/events?limit=1000 "
    )));
    let lower = heads[1].to_ascii_lowercase();
    assert!(lower.contains("x-organization-uuid: org-1"));
    assert!(lower.contains("anthropic-beta: oauth-2025-04-20"));
    assert!(lower.contains("authorization: bearer synthetic-test-login"));
}

#[test]
fn no_request_is_made_without_cloud_session_sharing() {
    let s = server(routes(page(RECEIPT, false)));
    let reader = Reader::for_test(s.base.clone(), false);
    assert_eq!(reader.profile(&FakeLogin::new()), Err(Refusal::NotOptedIn));
    assert_eq!(s.hits.load(Ordering::SeqCst), 0);
}

#[test]
fn redirects_are_not_followed() {
    let s = server(|path: &str| {
        if path == "/elsewhere" {
            (200, vec![], profile_body())
        } else {
            (302, vec![("Location".into(), "/elsewhere".into())], vec![])
        }
    });
    let reader = Reader::for_test(s.base.clone(), true);
    assert_eq!(reader.profile(&FakeLogin::new()), Err(Refusal::Unavailable));
    assert_eq!(s.hits.load(Ordering::SeqCst), 1);
}

#[test]
fn statuses_and_oversized_or_malformed_bodies_refuse() {
    for (status, body, refusal) in [
        (401, vec![], Refusal::Unauthorized),
        (403, vec![], Refusal::Unauthorized),
        (429, vec![], Refusal::RateLimited),
        (500, vec![], Refusal::Unavailable),
        (200, vec![b' '; (MAX_PROFILE + 1) as usize], Refusal::Limit),
        (
            200,
            b"{\"organization\":{\"uuid\":\"org-1\"}}".to_vec(),
            Refusal::Invalid,
        ),
        (
            200,
            b"{\"account\":{\"uuid\":\"a b\"},\"organization\":{\"uuid\":\"o\"}}".to_vec(),
            Refusal::Invalid,
        ),
    ] {
        let s = server(move |_: &str| (status, vec![], body.clone()));
        let reader = Reader::for_test(s.base.clone(), true);
        assert_eq!(reader.profile(&FakeLogin::new()), Err(refusal), "{status}");
    }
}

#[test]
fn an_incomplete_record_is_never_a_conclusion() {
    let s = server(routes(page(RECEIPT, true)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    assert_eq!(
        reader.witness(&login, &account, &expected(&args)),
        Ok(Witnessed::Incomplete)
    );
}

#[test]
fn a_complete_record_without_the_receipt_is_waiting() {
    let s = server(routes(page("native-chat-call-v1.other", false)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    assert_eq!(
        reader.witness(&login, &account, &expected(&args)),
        Ok(Witnessed::Waiting)
    );
}

#[test]
fn a_changed_login_or_invalid_session_refuses_before_reading() {
    let s = server(routes(page(RECEIPT, false)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    *login.0.lock().unwrap() = [8; 32];
    assert_eq!(
        reader.events(&login, &account, SESSION).err(),
        Some(Refusal::LoginChanged)
    );
    let login = FakeLogin::new();
    for session in ["cse_", "session_1", "cse_../x", "cse_a/b", "cse_a?b=1"] {
        assert_eq!(
            reader.events(&login, &account, session).err(),
            Some(Refusal::Invalid),
            "{session}"
        );
    }
    assert_eq!(s.hits.load(Ordering::SeqCst), 1);
}

#[test]
fn a_receipt_in_two_registered_sources_is_ambiguous() {
    let s = server(routes(page(RECEIPT, false)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    // The fake serves the same record for both reads: a receipt that two
    // sources report can never pick the first.
    let refused = locate(
        &reader,
        &login,
        &account,
        [expected(&args), expected(&args)],
    );
    assert_eq!(
        refused,
        Err(Refusal::Evidence(EvidenceRefusal::AmbiguousReceipt))
    );
    assert!(matches!(
        locate(&reader, &login, &account, [expected(&args)]),
        Ok(Witnessed::Found(_))
    ));
}

fn read(body: Vec<u8>) -> Result<Witnessed, Refusal> {
    let s = server(routes(body));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    reader.witness(&login, &account, &expected(&args))
}

#[test]
fn a_full_page_without_a_next_cursor_is_incomplete_not_complete() {
    // Even holding the receipt, a full page may hide a conflicting later event.
    assert_eq!(
        read(page_with(full(1000), json!({}))),
        Ok(Witnessed::Incomplete)
    );
    assert_eq!(
        read(page_with(full(1000), json!({"next_cursor": null}))),
        Ok(Witnessed::Incomplete)
    );
    assert!(matches!(
        read(page_with(full(999), json!({}))),
        Ok(Witnessed::Found(_))
    ));
}

#[test]
fn a_next_cursor_or_has_more_is_incomplete() {
    assert_eq!(read(page(RECEIPT, true)), Ok(Witnessed::Incomplete));
    assert_eq!(
        read(page_with(events(RECEIPT), json!({"has_more": true}))),
        Ok(Witnessed::Incomplete)
    );
    assert!(matches!(
        read(page_with(
            events(RECEIPT),
            json!({"has_more": false, "next_cursor": null})
        )),
        Ok(Witnessed::Found(_))
    ));
}

#[test]
fn an_absent_or_malformed_resume_cursor_refuses() {
    for resume in [
        Value::Null,
        json!(""),
        json!(7),
        json!("has space"),
        json!("x".repeat(1025)),
    ] {
        let body = if resume.is_null() {
            page_with(events(RECEIPT), json!({"resume_cursor": null}))
        } else {
            page_with(events(RECEIPT), json!({"resume_cursor": resume.clone()}))
        };
        assert_eq!(read(body), Err(Refusal::Invalid), "{resume}");
    }
}

#[test]
fn a_malformed_next_cursor_or_page_shape_refuses() {
    for extra in [
        json!({"next_cursor": ""}),
        json!({"next_cursor": 2}),
        json!({"next_cursor": {"after": "c2"}}),
        json!({"next_cursor": "a\nb"}),
        json!({"has_more": "yes"}),
        json!({"data": {}}),
    ] {
        assert_eq!(
            read(page_with(events(RECEIPT), extra.clone())),
            Err(Refusal::Invalid),
            "{extra}"
        );
    }
    assert_eq!(
        read(page_with(full(1001), json!({}))),
        Err(Refusal::Invalid)
    );
}
