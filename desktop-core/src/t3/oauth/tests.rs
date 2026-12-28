use super::*;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};

#[derive(Default)]
struct Script {
    foreign_token_endpoint: bool,
    redirect_token_exchange: bool,
    old_server: bool,
    read_only: bool,
    missing_tool: Option<&'static str>,
    invalid_environment: bool,
}

struct Request {
    path: String,
    method: String,
    headers: HashMap<String, String>,
    body: String,
}

struct Fixture {
    origin: String,
    address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Fixture {
    fn start(script: Script) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let origin = format!("http://{address}");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (origin, requests, stop) = (origin.clone(), requests.clone(), stop.clone());
            thread::spawn(move || {
                for connection in listener.incoming() {
                    let mut stream = connection.unwrap();
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let request = parse_request(&mut stream);
                    let (status, headers, body) = fixture_reply(&request, &origin, &script);
                    requests.lock().unwrap().push(request);
                    let body = body.map(|json| json.to_string()).unwrap_or_default();
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                }
            })
        };
        Self {
            origin,
            address,
            requests,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        let result = self.worker.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}

fn parse_request(stream: &mut TcpStream) -> Request {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut words = first.split_whitespace();
    let method = words.next().unwrap().to_string();
    let path = words.next().unwrap().to_string();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
    }
    let len = headers
        .get("content-length")
        .map_or(0, |value| value.parse().unwrap());
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    Request {
        path,
        method,
        headers,
        body: String::from_utf8(body).unwrap(),
    }
}

fn fixture_reply(
    request: &Request,
    origin: &str,
    script: &Script,
) -> (&'static str, &'static str, Option<Value>) {
    let response = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/.well-known/oauth-protected-resource/mcp") => json!({
            "resource": format!("{origin}/mcp"),
            "authorization_servers": [origin],
            "bearer_methods_supported": ["header"]
        }),
        ("GET", "/.well-known/oauth-authorization-server") => json!({
            "issuer": origin,
            "authorization_endpoint": format!("{origin}{AUTHORIZE_PATH}"),
            "registration_endpoint": format!("{origin}{REGISTER_PATH}"),
            "token_endpoint": if script.foreign_token_endpoint { format!("https://example.test{TOKEN_PATH}") } else { format!("{origin}{TOKEN_PATH}") },
            "revocation_endpoint": format!("{origin}{REVOKE_PATH}"),
            "code_challenge_methods_supported": ["S256"],
            "grant_types_supported": ["authorization_code"],
            "response_types_supported": ["code"],
            "token_endpoint_auth_methods_supported": ["none"],
            "authorization_response_iss_parameter_supported": true,
        }),
        ("POST", REGISTER_PATH) => {
            let registration: Value = serde_json::from_str(&request.body).unwrap();
            assert_eq!(registration["client_name"], "Agent Relay Desktop");
            assert_eq!(registration["token_endpoint_auth_method"], "none");
            return (
                "201 Created",
                "",
                Some(json!({
                    "client_id": "registered-desktop",
                    "redirect_uris": registration["redirect_uris"],
                    "token_endpoint_auth_method": "none",
                })),
            );
        }
        ("POST", TOKEN_PATH) if script.redirect_token_exchange => {
            return ("307 Temporary Redirect", "Location: /unexpected\r\n", None);
        }
        ("POST", TOKEN_PATH) => json!({
            "access_token": "fixture-token",
            "token_type": "Bearer",
            "scope": if script.read_only { "orchestration:read" } else { "orchestration:read orchestration:operate" },
            "expires_in": 3600,
        }),
        ("POST", REVOKE_PATH) => return ("200 OK", "", None),
        ("POST", "/mcp") => {
            assert_eq!(request.headers["authorization"], "Bearer fixture-token");
            let rpc: Value = serde_json::from_str(&request.body).unwrap();
            let result = match rpc["method"].as_str().unwrap() {
                "initialize" => json!({
                    "serverInfo": {"name": "T3 Code", "version": if script.old_server { "0.1.13" } else { "0.1.14" } },
                    "protocolVersion": t3::PROTOCOL_VERSION,
                    "capabilities": {"tools": {}},
                }),
                "notifications/initialized" => return ("202 Accepted", "", None),
                "tools/list" => {
                    let tools: Vec<_> = t3::REQUIRED_TOOLS
                        .into_iter()
                        .chain(["t3_thread_list"])
                        .filter(|tool| Some(*tool) != script.missing_tool)
                        .map(|name| json!({"name": name}))
                        .collect();
                    json!({"tools": tools})
                }
                "tools/call" => {
                    assert_eq!(rpc["params"]["name"], "t3_environment_read");
                    json!({"structuredContent": {"environmentId": if script.invalid_environment { "invalid/id" } else { "fixture-environment" }}})
                }
                _ => panic!("unexpected fixture MCP request"),
            };
            json!({"jsonrpc": "2.0", "id": rpc["id"], "result": result})
        }
        _ => panic!("unexpected fixture HTTP request"),
    };
    ("200 OK", "", Some(response))
}

fn auth_params(auth: &Authorization) -> HashMap<String, String> {
    let url = Url::parse(auth.authorization_url()).unwrap();
    assert_eq!(url.path(), AUTHORIZE_PATH);
    url.query_pairs().into_owned().collect()
}

fn callback_stream(auth: &Authorization, target: &str, host: &str) -> TcpStream {
    let mut client = TcpStream::connect(&auth.callback_host).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(client, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    client
}

fn finish_callback(
    auth: &mut Authorization,
    mut browser: TcpStream,
) -> (Result<Option<Authorized>, String>, String) {
    // A browser connect succeeding does not guarantee that the callback is
    // queued for accept. Poll as the Desktop client does.
    browser.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = loop {
        let result = auth.complete();
        if !matches!(result, Ok(None)) || browser.peek(&mut [0]).is_ok() {
            break result;
        }
        assert!(
            Instant::now() < deadline,
            "the callback browser never got a response"
        );
        thread::sleep(Duration::from_millis(5));
    };
    browser.set_nonblocking(false).unwrap();
    let mut reply = String::new();
    browser.read_to_string(&mut reply).unwrap();
    (result, reply)
}

fn callback_target(pairs: &[(&str, &str)]) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    format!("{CALLBACK_PATH}?{query}")
}

fn callback_code(auth: &mut Authorization) -> Result<Option<Authorized>, String> {
    let target = callback_target(&[
        ("state", &auth.state),
        ("iss", &auth.issuer),
        ("code", "approved-code"),
    ]);
    let client = callback_stream(auth, &target, &auth.callback_host);
    let (result, body) = finish_callback(auth, client);
    assert!(body.starts_with("HTTP/1.1 200 OK"));
    assert!(body.contains("Cache-Control: no-store"));
    assert!(!body.contains("approved-code"));
    result
}

fn form(request: &Request) -> HashMap<String, String> {
    assert_eq!(
        request.headers["content-type"],
        "application/x-www-form-urlencoded"
    );
    url::form_urlencoded::parse(request.body.as_bytes())
        .into_owned()
        .collect()
}

#[test]
fn pairs_over_loopback_and_revokes_the_issued_bearer() {
    let fixture = Fixture::start(Script::default());
    let mut auth = start(&fixture.origin).unwrap();
    assert!(auth.complete().unwrap().is_none());
    let params = auth_params(&auth);
    assert_eq!(params["resource"], format!("{}/mcp", fixture.origin));
    assert_eq!(params["response_type"], "code");
    assert_eq!(params["state"].len(), 43);
    assert_eq!(params["code_challenge_method"], "S256");
    assert_ne!(params["state"], auth.verifier);
    let paired = callback_code(&mut auth).unwrap().unwrap();
    assert_eq!(paired.environment_id, "fixture-environment");
    assert_eq!(paired.token, "fixture-token");
    assert!(
        paired.expires_at
            > SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs()
    );
    assert!(auth.complete().is_err());
    revoke(auth.resource(), &paired.client_id, &paired.token).unwrap();

    let requests = fixture.requests.lock().unwrap();
    let exchanges: Vec<_> = requests
        .iter()
        .filter(|request| request.path == TOKEN_PATH)
        .collect();
    assert_eq!(exchanges.len(), 1);
    let exchange = form(exchanges[0]);
    assert_eq!(exchange["code"], "approved-code");
    assert_eq!(exchange["grant_type"], "authorization_code");
    for key in ["redirect_uri", "client_id", "resource"] {
        assert_eq!(exchange[key], params[key]);
    }
    assert_eq!(exchange["code_verifier"].len(), 43);
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(exchange["code_verifier"].as_bytes())),
        params["code_challenge"]
    );
    let revocation = requests
        .iter()
        .find(|request| request.path == REVOKE_PATH)
        .unwrap();
    assert_eq!(form(revocation)["token"], "fixture-token");
}

#[test]
fn ignores_unverified_callbacks_and_accepts_an_authentic_denial() {
    let fixture = Fixture::start(Script::default());
    let mut auth = start(&fixture.origin).unwrap();
    let good = [
        ("state", auth.state.as_str()),
        ("iss", auth.issuer.as_str()),
        ("code", "code"),
    ];
    let invalid = [
        (
            callback_target(&[("state", "other"), good[1], good[2]]),
            auth.callback_host.clone(),
        ),
        (
            callback_target(&[good[0], ("iss", "http://other.test"), good[2]]),
            auth.callback_host.clone(),
        ),
        (
            callback_target(&[good[0], good[2]]),
            auth.callback_host.clone(),
        ),
        (
            callback_target(&[good[0], good[1], good[2], good[2]]),
            auth.callback_host.clone(),
        ),
        (
            callback_target(&[good[0], good[1], good[2], ("error", "access_denied")]),
            auth.callback_host.clone(),
        ),
        (callback_target(&good), "routed-elsewhere.test".into()),
        (
            callback_target(&good).replace(CALLBACK_PATH, "/other"),
            auth.callback_host.clone(),
        ),
    ];
    let denial = callback_target(&[
        good[0],
        good[1],
        ("error", "access_denied"),
        ("error_description", "private browser copy"),
    ]);
    for (target, host) in invalid {
        let client = callback_stream(&auth, &target, &host);
        let (result, reply) = finish_callback(&mut auth, client);
        assert!(result.unwrap().is_none());
        assert!(reply.starts_with("HTTP/1.1 400 Bad Request"));
    }
    let client = callback_stream(&auth, &denial, &auth.callback_host);
    assert!(
        matches!(finish_callback(&mut auth, client).0, Err(message) if message == "T3 Code sign-in was not approved.")
    );
    assert!(auth.complete().is_err());
    assert!(fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|request| request.path != TOKEN_PATH));
}

#[test]
fn rejects_off_origin_metadata_and_refuses_token_redirects() {
    let discovery = Fixture::start(Script {
        foreign_token_endpoint: true,
        ..Script::default()
    });
    assert!(start(&discovery.origin).is_err());
    assert_eq!(discovery.requests.lock().unwrap().len(), 2);

    let exchange = Fixture::start(Script {
        redirect_token_exchange: true,
        ..Script::default()
    });
    let mut auth = start(&exchange.origin).unwrap();
    assert!(callback_code(&mut auth).is_err());
    let requests = exchange.requests.lock().unwrap();
    assert_eq!(requests.last().unwrap().path, TOKEN_PATH);
}

#[test]
fn revokes_a_bearer_that_fails_version_tool_scope_or_environment_checks() {
    for script in [
        Script {
            old_server: true,
            ..Script::default()
        },
        Script {
            missing_tool: Some("t3_thread_list"),
            ..Script::default()
        },
        Script {
            missing_tool: Some("t3_thread_launch"),
            ..Script::default()
        },
        Script {
            read_only: true,
            ..Script::default()
        },
        Script {
            invalid_environment: true,
            ..Script::default()
        },
    ] {
        let fixture = Fixture::start(script);
        let mut auth = start(&fixture.origin).unwrap();
        assert!(callback_code(&mut auth).is_err());
        let requests = fixture.requests.lock().unwrap();
        let last = requests.last().unwrap();
        assert_eq!(last.path, REVOKE_PATH);
        assert_eq!(form(last)["token"], "fixture-token");
    }
}

#[test]
fn accepts_only_the_local_server_and_its_mcp_resource() {
    for input in [
        "http://127.0.0.1:3773",
        "http://127.0.0.1:3773/",
        "http://127.0.0.1:3773/mcp/",
    ] {
        assert_eq!(
            local_resource(input).unwrap().as_str(),
            "http://127.0.0.1:3773/mcp"
        );
    }
    assert_eq!(
        local_resource("http://[::1]:3773").unwrap().as_str(),
        "http://[::1]:3773/mcp"
    );
    for input in [
        "https://127.0.0.1:3773",
        "http://127.0.0.1:0",
        "http://example.com",
        "http://127.1:3773",
        "http://127.0.0.1@evil.test/",
        "http://127.0.0.1:3773/mcp#",
        "http://127.0.0.1:3773/mcp?x=1",
        "http://127.0.0.1:3773/x/../mcp",
        "http://127.0.0.1:3773\\mcp",
        "http://127.0.0.1:3773/other",
    ] {
        assert!(local_resource(input).is_err(), "accepted {input}");
    }
}
