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
fn numbered(mut data: Vec<Value>, first: usize) -> Vec<Value> {
    for (at, event) in data.iter_mut().enumerate() {
        event["sequence_num"] = json!(first + at);
    }
    data
}

fn page_with(mut data: Vec<Value>, extra: Value) -> Vec<u8> {
    for (at, event) in data.iter_mut().enumerate() {
        if event.get("sequence_num").is_none() {
            event["sequence_num"] = json!(at + 1);
        }
    }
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
fn a_repeated_cursor_is_never_a_conclusion() {
    // Every page names the same next cursor: it is followed once, and the
    // receipt already seen does not become a witness.
    let s = server(routes(page(RECEIPT, true)));
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    assert_eq!(
        reader.witness(&login, &account, &expected(&args)),
        Ok(Witnessed::Incomplete)
    );
    assert_eq!(s.hits.load(Ordering::SeqCst), 3);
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
fn has_more_without_a_next_cursor_is_incomplete() {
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

fn filler(count: usize) -> Vec<Value> {
    vec![json!({"payload":{"type":"keep_alive"}}); count]
}

/// Pages linked by `next_cursor` `p1`, `p2`, ...; the last one is terminal.
fn chain(pages: Vec<Vec<Value>>) -> Vec<Vec<u8>> {
    let last = pages.len() - 1;
    let mut first = 1;
    pages
        .into_iter()
        .enumerate()
        .map(|(at, data)| {
            let extra = if at < last {
                json!({"next_cursor": format!("p{}", at + 1)})
            } else {
                json!({})
            };
            let count = data.len();
            let page = page_with(numbered(data, first), extra);
            first += count;
            page
        })
        .collect()
}

/// Serves the profile, `pages[0]` without a cursor and `pages[n]` for `pn`,
/// calling `served(n)` before each page is sent.
fn paged(pages: Vec<Vec<u8>>, served: impl Fn(usize) + Send + 'static) -> Server {
    server(move |path: &str| {
        if path == "/api/oauth/profile" {
            return (200, vec![], profile_body());
        }
        let at = path
            .split_once("&cursor=p")
            .map_or(0, |(_, at)| at.parse().unwrap());
        served(at);
        match pages.get(at) {
            Some(body) => (200, vec![], body.clone()),
            None => (404, vec![], vec![]),
        }
    })
}

/// Witness the receipt across `pages`; also the number of event requests.
fn read_pages(pages: Vec<Vec<u8>>) -> (Result<Witnessed, Refusal>, usize) {
    let s = paged(pages, |_| {});
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    let result = reader.witness(&login, &account, &expected(&args));
    let requests = s.hits.load(Ordering::SeqCst) - 1;
    (result, requests)
}

#[test]
fn a_call_split_across_pages_is_found_in_either_order() {
    let call = events(RECEIPT);
    for (first, second) in [(0, 1), (1, 0)] {
        let mut full_page = filler(999);
        full_page.push(call[first].clone());
        let (result, requests) =
            read_pages(chain(vec![full_page, vec![], vec![call[second].clone()]]));
        let Ok(Witnessed::Found(witness)) = result else {
            panic!("{result:?}")
        };
        assert_eq!(witness.request_id, "req_1");
        assert_eq!(witness.call_id, "call_1");
        assert_eq!(requests, 3);
    }
}

#[test]
fn a_cursor_is_one_encoded_query_value() {
    let opaque = "a+b/c=&limit=1#x%2F?";
    let encoded = "a%2Bb%2Fc%3D%26limit%3D1%23x%252F%3F";
    let first = page_with(filler(1), json!({"next_cursor": opaque}));
    let last = page_with(numbered(events(RECEIPT), 2), json!({}));
    let s = server(move |path: &str| {
        if path == "/api/oauth/profile" {
            (200, vec![], profile_body())
        } else if path.contains("cursor=") {
            (200, vec![], last.clone())
        } else {
            (200, vec![], first.clone())
        }
    });
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    assert!(matches!(
        reader.witness(&login, &account, &expected(&args)),
        Ok(Witnessed::Found(_))
    ));
    let heads = s.heads.lock().unwrap();
    assert_eq!(heads.len(), 3);
    assert!(
        heads[2].starts_with(&format!(
            "GET /v1/code/sessions/{SESSION}/events?limit=1000&cursor={encoded} "
        )),
        "{}",
        heads[2]
    );
    assert!(heads[2]
        .to_ascii_lowercase()
        .contains("x-organization-uuid: org-1"));
}

#[test]
fn a_cursor_cycle_is_incomplete() {
    // p1 -> p2 -> p1: the receipt was seen, but no page proved the end.
    let pages = vec![
        page_with(events(RECEIPT), json!({"next_cursor": "p1"})),
        page_with(filler(1), json!({"next_cursor": "p2"})),
        page_with(filler(1), json!({"next_cursor": "p1"})),
    ];
    assert_eq!(read_pages(pages), (Ok(Witnessed::Incomplete), 3));
}

#[test]
fn a_later_page_needs_its_own_terminal_proof() {
    let first = || page_with(events(RECEIPT), json!({"next_cursor": "p1"}));
    for (last, result) in [
        (
            page_with(filler(1), json!({"resume_cursor": null})),
            Err(Refusal::Invalid),
        ),
        (
            page_with(filler(1), json!({"next_cursor": ""})),
            Err(Refusal::Invalid),
        ),
        (
            page_with(filler(1), json!({"next_cursor": "a\u{7f}b"})),
            Err(Refusal::Invalid),
        ),
        (
            page_with(filler(1), json!({"next_cursor": "x".repeat(1025)})),
            Err(Refusal::Invalid),
        ),
        (page_with(filler(1001), json!({})), Err(Refusal::Invalid)),
        (b"{\"data\":[".to_vec(), Err(Refusal::Invalid)),
        (
            page_with(filler(1000), json!({})),
            Ok(Witnessed::Incomplete),
        ),
        (
            page_with(filler(1), json!({"has_more": true})),
            Ok(Witnessed::Incomplete),
        ),
    ] {
        assert_eq!(read_pages(vec![first(), last]), (result, 2));
    }
    // The second page does not exist at all.
    assert_eq!(read_pages(vec![first()]), (Err(Refusal::Unavailable), 2));
}

#[test]
fn the_byte_bound_covers_every_page_together() {
    let padded = |extra: Value, bytes: usize| {
        let mut body = page_with(events(RECEIPT), extra);
        body.resize(bytes, b' ');
        body
    };
    let max = MAX_RECORD as usize;
    let first = padded(json!({"next_cursor": "p1"}), max - 4096);
    let mut last = page_with(numbered(filler(1), 3), json!({}));
    last.resize(4096, b' ');
    assert!(matches!(
        read_pages(vec![first.clone(), last.clone()]),
        (Ok(Witnessed::Found(_)), 2)
    ));
    last.push(b' ');
    assert_eq!(read_pages(vec![first, last]), (Err(Refusal::Limit), 2));
}

#[test]
fn the_event_bound_covers_every_page_together() {
    let pages = |last: usize| {
        let mut pages = vec![full(1000)];
        pages.extend(vec![filler(1000); 3]);
        pages.push(filler(last));
        chain(pages)
    };
    assert!(matches!(
        read_pages(pages(96)),
        (Ok(Witnessed::Found(_)), 5)
    ));
    assert_eq!(read_pages(pages(97)), (Err(Refusal::Limit), 5));
}

#[test]
fn more_pages_than_the_cap_are_incomplete() {
    let pages = |count: usize| {
        let mut pages = vec![events(RECEIPT)];
        pages.resize(count, filler(1));
        chain(pages)
    };
    assert!(matches!(
        read_pages(pages(MAX_PAGES)),
        (Ok(Witnessed::Found(_)), MAX_PAGES)
    ));
    assert_eq!(
        read_pages(pages(MAX_PAGES + 1)),
        (Ok(Witnessed::Incomplete), MAX_PAGES)
    );
}

#[test]
fn consent_withdrawn_between_pages_stops_the_next_request() {
    let consent = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let withdraw = consent.clone();
    let s = paged(chain(vec![events(RECEIPT), filler(1)]), move |_| {
        withdraw.store(false, Ordering::SeqCst)
    });
    let mut reader = Reader::for_test(s.base.clone(), true);
    reader.opted_in = Arc::new(move || consent.load(Ordering::SeqCst));
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let args = arguments();
    assert_eq!(
        reader.witness(&login, &account, &expected(&args)),
        Err(Refusal::NotOptedIn)
    );
    assert_eq!(s.hits.load(Ordering::SeqCst), 2);
}

#[test]
fn a_login_changed_between_pages_stops_the_next_request() {
    let login = Arc::new(FakeLogin::new());
    let changed = login.clone();
    let s = paged(chain(vec![events(RECEIPT), filler(1)]), move |_| {
        *changed.0.lock().unwrap() = [8; 32];
    });
    let reader = Reader::for_test(s.base.clone(), true);
    let account = reader.profile(login.as_ref()).unwrap();
    let args = arguments();
    assert_eq!(
        reader.witness(login.as_ref(), &account, &expected(&args)),
        Err(Refusal::LoginChanged)
    );
    assert_eq!(s.hits.load(Ordering::SeqCst), 2);
}

#[test]
fn a_duplicate_receipt_or_request_on_another_page_is_ambiguous() {
    let call = events(RECEIPT);
    let mut conflicting = call[1].clone();
    conflicting["payload"]["response"]["request_id"] = json!("req_2");
    for duplicate in [call[1].clone(), conflicting, call[0].clone()] {
        assert_eq!(
            read_pages(chain(vec![call.clone(), vec![duplicate]])),
            (Err(Refusal::Evidence(EvidenceRefusal::AmbiguousReceipt)), 2)
        );
    }
}

#[test]
fn joined_events_keep_the_providers_exact_bytes() {
    let first = br#"{"meta":{"data":[9]},"resume_cursor":"]}\"[","d\u0061ta" : [{"sequence_num":1,"n":1.10e2,"data":["]\\"]}],"next_cursor":"p1"}"#;
    let last = br#"{"data":[{"sequence_num":2,"z":0.30000000000000004,"a":"\u00e9"}, {"sequence_num":3,"n":1}],"resume_cursor":"r"}"#;
    let s = paged(vec![first.to_vec(), last.to_vec()], |_| {});
    let reader = Reader::for_test(s.base.clone(), true);
    let login = FakeLogin::new();
    let account = reader.profile(&login).unwrap();
    let page = reader.events(&login, &account, SESSION).unwrap();
    assert!(page.complete);
    assert_eq!(
        String::from_utf8(page.bytes).unwrap(),
        r#"{"data":[{"sequence_num":1,"n":1.10e2,"data":["]\\"]},{"sequence_num":2,"z":0.30000000000000004,"a":"\u00e9"}, {"sequence_num":3,"n":1}]}"#
    );
    assert_eq!(event_bytes(br#"{"data":[1],"data":[2]}"#), None);
    assert_eq!(
        event_bytes(br#" {"n" : 1 , "ok":true,"data": [ 1, 2 ] } "#),
        Some(&b" 1, 2 "[..])
    );
}

#[test]
fn terminal_cursor_does_not_hide_a_missing_prefix_or_gap() {
    for data in [numbered(events(RECEIPT), 2), {
        let mut data = numbered(events(RECEIPT), 1);
        data[1]["sequence_num"] = json!(3);
        data
    }] {
        assert_eq!(read(page_with(data, json!({}))), Ok(Witnessed::Incomplete));
    }
}

#[test]
fn native_sequence_must_be_valid_unique_and_can_arrive_out_of_order() {
    for sequence in [
        json!(null),
        json!(0),
        json!(-1),
        json!(1.5),
        json!("1x"),
        json!(""),
        json!(1),
    ] {
        let mut data = numbered(events(RECEIPT), 1);
        data[1]["sequence_num"] = sequence;
        assert_eq!(read(page_with(data, json!({}))), Err(Refusal::Invalid));
    }
    let mut bytes: Value = serde_json::from_slice(&page(RECEIPT, false)).unwrap();
    bytes["data"][1]
        .as_object_mut()
        .unwrap()
        .remove("sequence_num");
    assert_eq!(
        read(serde_json::to_vec(&bytes).unwrap()),
        Err(Refusal::Invalid)
    );
    let mut data = numbered(events(RECEIPT), 1);
    data[1]["sequence_num"] = json!("2");
    data.reverse();
    assert!(matches!(
        read(page_with(data, json!({}))),
        Ok(Witnessed::Found(_))
    ));
}

#[test]
fn duplicate_data_members_never_claim_an_empty_source() {
    assert_eq!(
        read(br#"{"data":[{"sequence_num":1}],"data":[],"resume_cursor":"r"}"#.to_vec()),
        Err(Refusal::Invalid)
    );
}
