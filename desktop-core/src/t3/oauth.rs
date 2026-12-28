//! T3 Code's public-client MCP OAuth flow. T3's own approval page collects
//! a pairing code when it needs one. Only the authorization URL leaves core.

use agent_relay_node::relay::harness::t3::{self, Connection, SystemMcpHttp, T3Credential};
use agent_relay_node::relay::workspace::Secret;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::{Host, Url};

const AUTHORIZE_PATH: &str = "/oauth/mcp/authorize";
const REGISTER_PATH: &str = "/oauth/mcp/register";
const TOKEN_PATH: &str = "/oauth/mcp/token";
const REVOKE_PATH: &str = "/oauth/mcp/revoke";
const CALLBACK_PATH: &str = "/t3-code/callback";
const HTTP_TIMEOUT: Duration = Duration::from_secs(5);
const CALLBACK_TIMEOUT: Duration = Duration::from_millis(500);
const AUTHORIZATION_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const MAX_HEADERS: usize = 16 * 1024;
const MAX_JSON: u64 = 64 * 1024;

pub(super) struct Authorized {
    pub(super) client_id: String,
    pub(super) token: String,
    pub(super) expires_at: u64,
    pub(super) environment_id: String,
}

pub(super) struct Authorization {
    listener: Option<TcpListener>,
    callback_host: String,
    client_id: String,
    resource: String,
    issuer: String,
    state: String,
    verifier: String,
    authorization_url: String,
    deadline: Instant,
}

#[derive(Deserialize)]
struct ProtectedResource {
    resource: String,
    authorization_servers: Vec<String>,
    bearer_methods_supported: Vec<String>,
}

#[derive(Deserialize)]
struct AuthorizationServer {
    issuer: String,
    authorization_endpoint: String,
    registration_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: String,
    code_challenge_methods_supported: Vec<String>,
    grant_types_supported: Vec<String>,
    response_types_supported: Vec<String>,
    token_endpoint_auth_methods_supported: Vec<String>,
    authorization_response_iss_parameter_supported: bool,
}

#[derive(Deserialize)]
struct RegisteredClient {
    client_id: String,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    expires_in: u64,
    scope: String,
}

enum Callback {
    Code(String),
    Denied,
}

fn local_resource(server_url: &str) -> Result<Url, String> {
    let invalid = || {
        "Enter the address of a local T3 Code server, such as http://127.0.0.1:3773.".to_string()
    };
    let server_url = server_url.trim();
    if server_url.len() > 2048
        || server_url.bytes().any(|byte| {
            byte.is_ascii_whitespace()
                || byte.is_ascii_control()
                || matches!(byte, b'\\' | b'?' | b'#' | b'@')
        })
    {
        return Err(invalid());
    }
    // Validate and pin the authority before Url can normalize unusual spellings.
    let pinned = t3::loopback_url(server_url).map_err(|_| invalid())?;
    let mut url = Url::parse(&pinned).map_err(|_| invalid())?;
    if !matches!(
        url.host(),
        Some(Host::Ipv4(Ipv4Addr::LOCALHOST) | Host::Ipv6(Ipv6Addr::LOCALHOST))
    ) || url.port() == Some(0)
        || !matches!(
            server_url.splitn(4, '/').nth(3),
            None | Some("" | "mcp" | "mcp/")
        )
    {
        return Err(invalid());
    }
    url.set_path("/mcp");
    Ok(url)
}

fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(HTTP_TIMEOUT)
        .timeout(HTTP_TIMEOUT)
        .build()
}

fn json_reply<T: DeserializeOwned>(
    response: Result<ureq::Response, ureq::Error>,
    message: &str,
) -> Result<T, String> {
    let response = response.map_err(|_| message.to_string())?;
    if !(200..300).contains(&response.status()) {
        return Err(message.into());
    }
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_JSON + 1)
        .read_to_end(&mut body)
        .map_err(|_| message.to_string())?;
    if body.len() as u64 > MAX_JSON {
        return Err(message.into());
    }
    serde_json::from_slice(&body).map_err(|_| message.to_string())
}

fn includes(values: &[String], wanted: &str) -> bool {
    values.iter().any(|value| value == wanted)
}

fn discover(agent: &ureq::Agent, resource: &str, issuer: &str) -> Result<(), String> {
    const DISCOVERY_FAILURE: &str = "Could not discover MCP sign-in on this T3 Code server. Check the address and use T3 Code 0.1.14 or later.";
    let resource_metadata: ProtectedResource = json_reply(
        agent
            .get(&format!(
                "{issuer}/.well-known/oauth-protected-resource/mcp"
            ))
            .call(),
        DISCOVERY_FAILURE,
    )?;
    if resource_metadata.resource != resource
        || !includes(&resource_metadata.authorization_servers, issuer)
        || !includes(&resource_metadata.bearer_methods_supported, "header")
    {
        return Err(DISCOVERY_FAILURE.into());
    }
    let metadata: AuthorizationServer = json_reply(
        agent
            .get(&format!("{issuer}/.well-known/oauth-authorization-server"))
            .call(),
        DISCOVERY_FAILURE,
    )?;
    if metadata.issuer != issuer
        || metadata.authorization_endpoint != format!("{issuer}{AUTHORIZE_PATH}")
        || metadata.registration_endpoint != format!("{issuer}{REGISTER_PATH}")
        || metadata.token_endpoint != format!("{issuer}{TOKEN_PATH}")
        || metadata.revocation_endpoint != format!("{issuer}{REVOKE_PATH}")
        || !includes(&metadata.code_challenge_methods_supported, "S256")
        || !includes(&metadata.grant_types_supported, "authorization_code")
        || !includes(&metadata.response_types_supported, "code")
        || !includes(&metadata.token_endpoint_auth_methods_supported, "none")
        || !metadata.authorization_response_iss_parameter_supported
    {
        return Err(DISCOVERY_FAILURE.into());
    }
    Ok(())
}

fn random_url_value() -> Result<String, String> {
    let mut bytes = [0_u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| "Could not start T3 Code sign-in.".to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn start(server_url: &str) -> Result<Authorization, String> {
    let resource = local_resource(server_url)?;
    let issuer = resource.origin().ascii_serialization();
    let agent = http();
    discover(&agent, resource.as_str(), &issuer)?;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|_| "Could not open a local T3 Code callback port.".to_string())?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not find the local T3 Code callback port.".to_string())?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|_| "Could not open a local T3 Code callback port.".to_string())?;
    let callback_host = format!("127.0.0.1:{port}");
    let redirect_uri = format!("http://{callback_host}{CALLBACK_PATH}");
    let state = random_url_value()?;
    let verifier = random_url_value()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

    const REGISTRATION_FAILURE: &str = "T3 Code could not register Agent Relay Desktop.";
    let client: RegisteredClient = json_reply(
        agent
            .post(&format!("{issuer}{REGISTER_PATH}"))
            .send_json(json!({
                "client_name": "Agent Relay Desktop",
                "redirect_uris": [&redirect_uri],
                "grant_types": ["authorization_code"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            })),
        REGISTRATION_FAILURE,
    )?;
    if client.redirect_uris != [redirect_uri.as_str()]
        || client.token_endpoint_auth_method != "none"
        || !visible_ascii(&client.client_id, 10_240)
    {
        return Err(REGISTRATION_FAILURE.into());
    }

    let mut authorization_url = resource.clone();
    authorization_url.set_path(AUTHORIZE_PATH);
    authorization_url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", &client.client_id),
        ("redirect_uri", &redirect_uri),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", &state),
        ("resource", resource.as_str()),
    ]);
    Ok(Authorization {
        listener: Some(listener),
        callback_host,
        client_id: client.client_id,
        resource: resource.into(),
        issuer,
        state,
        verifier,
        authorization_url: authorization_url.into(),
        deadline: Instant::now() + AUTHORIZATION_TIMEOUT,
    })
}

fn visible_ascii(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.bytes().all(|byte| byte.is_ascii_graphic())
}

impl Authorization {
    pub(super) fn authorization_url(&self) -> &str {
        &self.authorization_url
    }

    pub(super) fn resource(&self) -> &str {
        &self.resource
    }

    /// Poll once. A pending browser connection is read with a short deadline.
    /// A verified code is spent at most once, even if the exchange fails.
    pub(super) fn complete(&mut self) -> Result<Option<Authorized>, String> {
        if Instant::now() >= self.deadline {
            self.listener.take();
            return Err("T3 Code sign-in timed out. Start it again from Agent Relay.".into());
        }
        let listener = self
            .listener
            .as_ref()
            .ok_or("Start a new T3 Code sign-in.")?;
        let (mut stream, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
            Err(_) => return Err("Could not receive the T3 Code browser callback.".into()),
        };
        let callback = read_request(&mut stream).and_then(|request| self.callback(&request));
        match callback {
            None => {
                respond(
                    &mut stream,
                    "400 Bad Request",
                    "This T3 Code sign-in callback was not recognized.",
                );
                Ok(None)
            }
            Some(Callback::Denied) => {
                self.listener.take();
                respond(
                    &mut stream,
                    "200 OK",
                    "T3 Code sign-in was not approved. Return to Agent Relay to try again.",
                );
                Err("T3 Code sign-in was not approved.".into())
            }
            Some(Callback::Code(code)) => {
                self.listener.take();
                respond(
                    &mut stream,
                    "200 OK",
                    "Return to Agent Relay to finish connecting T3 Code.",
                );
                drop(stream);
                self.exchange(&code).map(Some)
            }
        }
    }

    fn callback(&self, request: &str) -> Option<Callback> {
        let (head, _) = request.split_once("\r\n\r\n")?;
        let mut lines = head.split("\r\n");
        let line = lines.next()?;
        let mut parts = line.split(' ');
        let (Some("GET"), Some(target), Some("HTTP/1.1"), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let hosts = lines.filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        });
        if !hosts.eq([self.callback_host.as_str()]) {
            return None;
        }
        let (path, query) = target.split_once('?')?;
        if path != CALLBACK_PATH || query.contains('#') {
            return None;
        }
        let mut parameters = std::collections::HashMap::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if parameters.insert(key, value).is_some() {
                return None;
            }
        }
        if parameters.get("state")?.as_ref() != self.state
            || parameters.get("iss")?.as_ref() != self.issuer
        {
            return None;
        }
        match (parameters.get("code"), parameters.get("error")) {
            (Some(code), None) if visible_ascii(code, 4096) => {
                Some(Callback::Code(code.to_string()))
            }
            (None, Some(_)) => Some(Callback::Denied),
            _ => None,
        }
    }

    fn exchange(&self, code: &str) -> Result<Authorized, String> {
        const TOKEN_FAILURE: &str = "T3 Code could not finish sign-in. Reconnect from Agent Relay.";
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Check this computer's clock before connecting T3 Code.".to_string())?;
        let redirect_uri = format!("http://{}{CALLBACK_PATH}", self.callback_host);
        let response: TokenResponse = json_reply(
            http()
                .post(&format!("{}{TOKEN_PATH}", self.issuer))
                .send_form(&[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", &redirect_uri),
                    ("client_id", &self.client_id),
                    ("code_verifier", &self.verifier),
                    ("resource", &self.resource),
                ]),
            TOKEN_FAILURE,
        )?;
        let token = response.access_token;
        if !visible_ascii(&token, 8192) {
            return Err(TOKEN_FAILURE.into());
        }
        let result = (|| {
            let expires_at = started
                .as_secs()
                .checked_add(response.expires_in)
                .filter(|_| {
                    response.expires_in > 0 && response.token_type.eq_ignore_ascii_case("Bearer")
                })
                .ok_or(TOKEN_FAILURE)?;
            if !["orchestration:read", "orchestration:operate"]
                .iter()
                .all(|required| {
                    response
                        .scope
                        .split_ascii_whitespace()
                        .any(|scope| scope == *required)
                })
            {
                return Err("T3 Code granted read-only access. Reconnect and approve access to send messages.".into());
            }
            let environment_id = verify_environment(&self.resource, &token)?;
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| TOKEN_FAILURE)?;
            if now.as_secs() >= expires_at {
                return Err(TOKEN_FAILURE.into());
            }
            Ok((expires_at, environment_id))
        })();
        match result {
            Ok((expires_at, environment_id)) => Ok(Authorized {
                client_id: self.client_id.clone(),
                token,
                expires_at,
                environment_id,
            }),
            Err(error) => {
                let _ = revoke(&self.resource, &self.client_id, &token);
                Err(error)
            }
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    let deadline = Instant::now() + CALLBACK_TIMEOUT;
    let mut head = Vec::new();
    let mut buffer = [0_u8; 1024];
    while head.len() < MAX_HEADERS {
        stream
            .set_read_timeout(Some(deadline.checked_duration_since(Instant::now())?))
            .ok()?;
        let remaining = buffer.len().min(MAX_HEADERS - head.len());
        let count = stream.read(&mut buffer[..remaining]).ok()?;
        if count == 0 {
            return None;
        }
        head.extend_from_slice(&buffer[..count]);
        if let Some(end) = head.windows(4).position(|window| window == b"\r\n\r\n") {
            head.truncate(end + 4);
            return String::from_utf8(head).ok();
        }
    }
    None
}

fn respond(stream: &mut TcpStream, status: &str, message: &str) {
    // The response only contains static copy. Remove the now-spent code and
    // state from the browser's location without opening another connection.
    const CLEAN_URL: &str = "history.replaceState(null,'','/done')";
    let script_hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(CLEAN_URL));
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>T3 Code sign-in</title><p>{message}</p><script>{CLEAN_URL}</script>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; script-src 'sha256-{script_hash}'; frame-ancestors 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.set_write_timeout(Some(CALLBACK_TIMEOUT));
    let _ = stream.write_all(response.as_bytes());
}

fn verify_environment(resource: &str, token: &str) -> Result<String, String> {
    const CHECK_FAILURE: &str = "Agent Relay could not verify MCP access to this T3 Code server.";
    let credential = T3Credential {
        mcp_url: resource.into(),
        token: Secret::new(token),
        sign_in: String::new(),
        expected_environment: None,
        full_access: false,
    };
    let mut connection = Connection::open(&SystemMcpHttp, &credential, HTTP_TIMEOUT)
        .map_err(|_| CHECK_FAILURE.to_string())?;
    if !t3::parse_version(&connection.version).is_some_and(|version| version >= t3::VERSION_FLOOR) {
        return Err("T3 Code 0.1.14 or later is required.".into());
    }
    let tools = connection
        .tool_names()
        .map_err(|_| CHECK_FAILURE.to_string())?;
    if !t3::REQUIRED_TOOLS
        .iter()
        .copied()
        .chain(["t3_thread_list"])
        .all(|tool| tools.contains(tool))
    {
        return Err("T3 Code did not grant the MCP tools Agent Relay needs. Check your T3 Code version and approval access.".into());
    }
    connection
        .call("t3_environment_read", json!({}))
        .ok()
        .and_then(|answer| answer.get("environmentId")?.as_str().map(str::to_string))
        .filter(|id| t3::is_target_id(&t3::target_id(id, "validation")))
        .ok_or_else(|| "T3 Code did not return a valid environment ID.".into())
}

pub(super) fn revoke(resource: &str, _client_id: &str, token: &str) -> Result<(), String> {
    let resource = local_resource(resource)?;
    let url = format!("{}{REVOKE_PATH}", resource.origin().ascii_serialization());
    // T3 revokes by possession of the token. Its public-client endpoint
    // needs neither the client ID nor a client secret.
    match http()
        .post(&url)
        .send_form(&[("token", token), ("token_type_hint", "access_token")])
    {
        Ok(response) if (200..300).contains(&response.status()) => Ok(()),
        _ => Err("T3 Code could not revoke this sign-in.".into()),
    }
}

#[cfg(test)]
mod tests;
